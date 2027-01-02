//! `home` 页面：搜索、分类标签、继续观看与推荐货架；只依赖 `pholix-ui`、`pholix-core`。
//!
//! 首页不再呈现站点/配置：站点只是后台供给，界面单位是片子。
//! 推荐与分类融合在同一页：标签条切到某个分类时，内容区换成该分类的海报网格。
//! 页头标题就是首页的范围（全部片源 / 某个片源），点开是范围抽屉；
//! 选了片源且当前分类带筛选条件时，标签条末尾多一个「筛选」，点开是筛选抽屉。

use pholix_core::model::{Filter, Site};
use pholix_ui::ListCursor;
use rune::{El, col, el, row, text};

/// 电视顶部菜单项数：片源 / 搜索 / 直播 / 我的。
pub const HOME_MENU_ITEMS: usize = 4;

/// 首页最近观看条目的显示数据；记录读取由宿主完成。
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryPreview {
    /// 片名。
    pub name: String,
    /// 副标题：剧集与剩余时长（如「第2集 · 剩余 12 分钟」）。
    pub remark: String,
    /// 观看进度 0..1；不大于 0 时不画进度条。
    pub progress: f32,
}

/// 货架海报的显示数据。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PosterPreview {
    /// 片名。
    pub name: String,
    /// 备注角标（如「更新至 12 集」）；空串不显示。
    pub remark: String,
    /// 年份角标（`vod_year`）；空串不显示。
    pub year: String,
}

/// 搜索框可见性回调：宿主状态 + 搜索框是否在视口内 + 事务。
type SearchVisibilityObserver<S> = Box<dyn Fn(&mut S, bool, &mut rune::Tx) + 'static>;

/// 首页一个推荐货架。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ShelfPreview {
    /// 货架标题（来自分类名或「推荐」）。
    pub title: String,
    /// 货架里的片子。
    pub items: Vec<PosterPreview>,
}

/// 首页状态。
#[derive(Debug, Default)]
pub struct HomeState {
    sites: Vec<Site>,
    /// 扁平海报焦点（按货架顺序展平）。
    cursor: ListCursor,
    wall: Option<rune::Image>,
    logo: Option<rune::Image>,
    history: Vec<HistoryPreview>,
    history_covers: Vec<Option<rune::Image>>,
    shelves: Vec<ShelfPreview>,
    shelf_covers: Vec<Vec<Option<rune::Image>>>,
    /// 推荐货架后台请求在途。
    feed_loading: bool,
    /// 零配置首启：正在后台寻找内置片源。
    source_loading: bool,
    clock: Option<String>,
    clock_frozen: bool,
    /// 最近一次配置加载失败的原因；空态页把它作为补充说明。
    config_error: Option<String>,
    /// 配置里因缺少 Java/Node 插件运行时被跳过的可见站点数。
    skipped_sites: usize,
    skipped_java: usize,
    skipped_node: usize,
    /// 配置里可用站点的总数（含被用户停用的项）。
    total_sites: usize,
    /// 分类标签名（不含「推荐」）；聚合首页时按来源站点收集。
    categories: Vec<String>,
    /// 当前标签：0 为推荐，`1..=categories.len()` 依次对应分类标签。
    active_tab: usize,
    /// 键盘/遥控焦点是否停在分类标签条上。
    tab_focus: bool,
    /// 已收藏作品的作品键；货架海报左上角五角星按它显示实心/空心。
    favorites: std::collections::HashSet<String>,
    /// 搜索框已滚出视口：页头在「收藏」左侧补一个搜索快捷图标，搜索框可见时隐藏。
    search_hidden: bool,
    /// 当前分类可选的筛选条件数；为 0 时标签条末尾没有「筛选」。
    filters_available: usize,
    /// 其中已生效（用户选了具体值）的条件数，显示在「筛选」按钮上。
    filters_active: usize,
    /// 键盘/遥控焦点停在标签条末尾的「筛选」上。
    filter_focus: bool,
}

/// 首页的浮层：范围抽屉或筛选抽屉。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HomeSheet {
    /// 范围抽屉。`cursor` 是键盘光标所在的行（`0` 是「全部」，之后按片源顺序）；
    /// 打开时是 `None`，还没按过方向键，确认只是收起。
    Scope { cursor: Option<usize> },
    /// 筛选抽屉：每个条件一个选项（`None` 是「全部」），`row` 是键盘焦点所在的条件。
    Filters {
        choices: Vec<Option<usize>>,
        row: usize,
    },
}

/// 选项按钮的高：与触控下限一致，横竖屏都不变。
const OPTION_HEIGHT: f32 = 44.0;

impl HomeSheet {
    /// 键盘焦点所在元素的 key，遥控器移动后把它滚进视口；范围抽屉没移动过光标时用 `current`。
    #[must_use]
    pub fn selection_key(&self, current: usize) -> String {
        match self {
            Self::Scope { cursor } => format!("home-scope-{}", cursor.unwrap_or(current)),
            Self::Filters { row, .. } => format!("home-filter-row-{row}"),
        }
    }

    /// 浮层：范围抽屉列出「全部」与每个片源一行；筛选抽屉每个条件一组、值横向铺开。
    #[must_use]
    pub fn view(
        &self,
        sites: &[Site],
        current: Option<&Site>,
        filters: &[Filter],
        theme: &pholix_ui::Theme,
    ) -> El {
        match self {
            Self::Scope { cursor } => scope_sheet(sites, current, *cursor, theme),
            Self::Filters { choices, row } => filters_sheet(filters, choices, *row, theme),
        }
    }
}

/// 当前范围在范围抽屉里的行号：`0` 是「全部」，之后按片源顺序。
fn scope_row_of(sites: &[Site], current: Option<&Site>) -> usize {
    current
        .and_then(|current| sites.iter().position(|site| site.key == current.key))
        .map_or(0, |position| position + 1)
}

/// 范围抽屉：一行一个片源，完整站名；当前范围填色，键盘光标描边。
fn scope_sheet(
    sites: &[Site],
    current: Option<&Site>,
    cursor: Option<usize>,
    theme: &pholix_ui::Theme,
) -> El {
    let pal = theme.tv();
    let current_row = scope_row_of(sites, current);
    let mut body = pholix_ui::sheet_body("home-scope-rows", 4.0);
    body = body.child(pholix_ui::focus_ring(
        "home-scope-focus-0",
        cursor == Some(0),
        pholix_ui::tap_row(
            pholix_ui::t!("home.scope_all"),
            current.is_none(),
            "home-scope-0".to_owned(),
            theme,
            pholix_ui::Tap::HomeScopeSite(0),
        ),
        pal,
    ));
    for (index, site) in sites.iter().enumerate() {
        let row = index + 1;
        let name = site.name.trim();
        let name = if name.is_empty() {
            site.key.as_str()
        } else {
            name
        };
        body = body.child(pholix_ui::focus_ring(
            &format!("home-scope-focus-{row}"),
            cursor == Some(row),
            pholix_ui::tap_row(
                name,
                row == current_row,
                format!("home-scope-{row}"),
                theme,
                pholix_ui::Tap::HomeScopeSite(row),
            ),
            pal,
        ));
    }
    pholix_ui::titled_sheet(
        "home-scope-sheet",
        pholix_ui::t!("home.scope_title"),
        pholix_ui::Tap::HomeSheetClose,
        None,
        body,
        theme,
    )
}

/// 筛选抽屉：条件名当小标题，值在下面整行铺开；头部「重置」「确定」。
fn filters_sheet(
    filters: &[Filter],
    choices: &[Option<usize>],
    focus: usize,
    theme: &pholix_ui::Theme,
) -> El {
    let pal = theme.tv();
    let mut body = pholix_ui::sheet_body("home-filter-rows", 14.0);
    for (index, filter) in filters
        .iter()
        .filter(|filter| filter.is_usable())
        .enumerate()
    {
        let mut options = row()
            .key(format!("home-filter-options-{index}"))
            .flex_wrap()
            .gap(8.0);
        options = options.child(
            pholix_ui::tap_button_selected(
                pholix_ui::t!("home.filter_all"),
                choices.get(index) == Some(&None),
                format!("home-filter-{index}-all"),
                theme,
                pholix_ui::Tap::HomeFilterClear(index),
            )
            .h(OPTION_HEIGHT),
        );
        for (value_index, value) in filter.sent_values().enumerate() {
            options = options.child(
                pholix_ui::tap_button_selected(
                    &value.n,
                    choices.get(index) == Some(&Some(value_index)),
                    format!("home-filter-{index}-{value_index}"),
                    theme,
                    pholix_ui::Tap::HomeFilterValue(index, value_index),
                )
                .h(OPTION_HEIGHT),
            );
        }
        let group = col()
            .key(format!("home-filter-row-{index}"))
            .w_full()
            .gap(10.0)
            .child(
                text(filter.name.clone())
                    .key(format!("home-filter-label-{index}"))
                    .font(pholix_ui::tv::label_style())
                    .color(pal.ink_muted),
            )
            .child(options);
        body = body.child(pholix_ui::focus_ring(
            &format!("home-filter-focus-{index}"),
            focus == index,
            group,
            pal,
        ));
    }
    let actions = row()
        .key("home-filters-actions")
        .gap(8.0)
        .child(
            pholix_ui::tap_button(
                pholix_ui::t!("home.filter_reset"),
                "home-filter-reset".to_owned(),
                theme,
                pholix_ui::Tap::HomeFilterReset,
            )
            .h(OPTION_HEIGHT),
        )
        .child(
            pholix_ui::tap_button_primary(
                pholix_ui::t!("home.filter_apply"),
                "home-filter-apply".to_owned(),
                theme,
                pholix_ui::Tap::HomeFilterApply,
            )
            .h(OPTION_HEIGHT),
        );
    pholix_ui::titled_sheet(
        "home-filters-sheet",
        pholix_ui::t!("home.filters"),
        pholix_ui::Tap::HomeSheetClose,
        Some(actions),
        body,
        theme,
    )
}
impl HomeState {
    #[must_use]
    pub fn new(sites: Vec<Site>) -> Self {
        // 首页同样跳过 `hide == 1` 的站点。
        let sites: Vec<Site> = sites
            .into_iter()
            .filter(|site| site.hide != Some(1))
            .collect();
        let sites_count = sites.len();
        Self {
            sites,
            cursor: ListCursor::new(0),
            wall: None,
            logo: None,
            history: Vec::new(),
            history_covers: Vec::new(),
            shelves: Vec::new(),
            shelf_covers: Vec::new(),
            feed_loading: false,
            source_loading: false,
            clock: None,
            clock_frozen: false,
            config_error: None,
            skipped_sites: 0,
            skipped_java: 0,
            skipped_node: 0,
            total_sites: sites_count,
            categories: Vec::new(),
            active_tab: 0,
            tab_focus: false,
            favorites: std::collections::HashSet::new(),
            search_hidden: false,
            filters_available: 0,
            filters_active: 0,
            filter_focus: false,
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

    /// 配置 `wallpaper` 解码后的背景；重复设置会替换旧图。
    pub fn set_wall(&mut self, wall: rune::Image) {
        self.wall = Some(wall);
    }

    /// 配置 `logo` 解码后的圆角标志。
    pub fn set_logo(&mut self, logo: rune::Image) {
        self.logo = Some(logo);
    }

    /// 最近观看（`home_history` 行）；替换列表时清空旧封面槽。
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

    /// 替换推荐货架；海报焦点夹到新范围内，旧封面槽作废。
    /// 更新已收藏作品键（宿主在货架更新或收藏变化后同步）。
    pub fn set_favorites(&mut self, keys: impl IntoIterator<Item = String>) {
        self.favorites = keys.into_iter().collect();
    }

    pub fn set_shelves(&mut self, shelves: Vec<ShelfPreview>) {
        self.shelf_covers = shelves
            .iter()
            .map(|shelf| vec![None; shelf.items.len()])
            .collect();
        self.cursor.reset(flat_len(&shelves));
        self.shelves = shelves;
    }

    #[must_use]
    pub fn shelves(&self) -> &[ShelfPreview] {
        &self.shelves
    }

    /// 收下第 `shelf` 个货架第 `index` 张海报的封面；越界或换批后忽略。
    pub fn set_shelf_cover(&mut self, shelf: usize, index: usize, cover: rune::Image) -> bool {
        let Some(slot) = self
            .shelf_covers
            .get_mut(shelf)
            .and_then(|covers| covers.get_mut(index))
        else {
            return false;
        };
        *slot = Some(cover);
        true
    }

    /// 推荐货架后台请求是否在途。
    pub fn set_feed_loading(&mut self, loading: bool) {
        self.feed_loading = loading;
    }

    #[must_use]
    pub fn feed_loading(&self) -> bool {
        self.feed_loading
    }

    /// 内置推荐源是否正在后台拉取。
    pub fn set_source_loading(&mut self, loading: bool) {
        self.source_loading = loading;
    }

    #[must_use]
    pub fn source_loading(&self) -> bool {
        self.source_loading
    }

    /// 工具栏时钟文本（`HH:MM`）；空串/未设置时不显示。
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
            self.clock = Some("09:20".to_owned());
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

    /// 记录因缺少插件运行时被跳过的可见站点数。
    pub fn set_skipped_sites(&mut self, count: usize) {
        self.skipped_sites = count;
    }

    /// 记录被跳过的 Java/Node 源数量；由「我的 → 内容源」解释具体原因。
    pub fn set_skipped_breakdown(&mut self, java: usize, node: usize) {
        self.skipped_java = java;
        self.skipped_node = node;
    }

    #[must_use]
    pub fn skipped_java(&self) -> usize {
        self.skipped_java
    }

    #[must_use]
    pub fn skipped_node(&self) -> usize {
        self.skipped_node
    }

    /// 用启用中的站点替换列表；保留公告、历史、壁纸与跳过统计。
    pub fn set_sites(&mut self, sites: Vec<Site>) {
        self.sites = sites
            .into_iter()
            .filter(|site| site.hide != Some(1))
            .collect();
    }

    /// 记录配置里可用站点总数（含用户停用项）。
    pub fn set_total_sites(&mut self, total: usize) {
        self.total_sites = total;
    }

    #[must_use]
    pub fn skipped_sites(&self) -> usize {
        self.skipped_sites
    }

    /// 替换分类标签；当前标签越界时回到「推荐」。
    pub fn set_categories(&mut self, categories: Vec<String>) {
        let mut cleaned: Vec<String> = Vec::new();
        for category in categories {
            let name = category.trim().to_owned();
            if name.is_empty() || cleaned.iter().any(|existing| existing == &name) {
                continue;
            }
            cleaned.push(name);
        }
        self.categories = cleaned;
        if self.active_tab > self.categories.len() {
            self.active_tab = 0;
        }
        if self.categories.is_empty() {
            self.tab_focus = false;
        }
        self.filter_focus = false;
    }

    /// 当前分类可选的筛选条件数与其中已生效的条数；可选为 0 时标签条末尾不显示「筛选」。
    pub fn set_filters(&mut self, available: usize, active: usize) -> bool {
        if self.filters_available == available && self.filters_active == active {
            return false;
        }
        self.filters_available = available;
        self.filters_active = active;
        self.filter_focus = false;
        true
    }

    /// 分类标签名（不含「推荐」）。
    #[must_use]
    pub fn categories(&self) -> &[String] {
        &self.categories
    }

    /// 当前标签：0 为推荐，其余对应 `categories()` 的下标加一。
    #[must_use]
    pub fn active_tab(&self) -> usize {
        self.active_tab
    }

    /// 切换当前标签；越界或未变化返回 `false`。
    pub fn set_active_tab(&mut self, index: usize) -> bool {
        if index > self.categories.len() || index == self.active_tab {
            return false;
        }
        self.active_tab = index;
        self.filter_focus = false;
        true
    }

    /// 焦点是否在分类标签条上。
    #[must_use]
    pub fn tab_focus(&self) -> bool {
        self.tab_focus
    }

    /// 进入/离开分类标签条；没有分类标签时不能进入。
    pub fn set_tab_focus(&mut self, focus: bool) -> bool {
        if focus && self.categories.is_empty() {
            return false;
        }
        if self.tab_focus == focus {
            return false;
        }
        self.tab_focus = focus;
        true
    }

    /// 标签条内左右移动（不循环）；返回是否切换了标签。
    pub fn move_tab(&mut self, forward: bool) -> bool {
        if !self.tab_focus {
            return false;
        }
        if forward {
            // 最后一个标签再往右是「筛选」；没有「筛选」就停住。
            if self.active_tab == self.categories.len() {
                if self.filters_available > 0 && !self.filter_focus {
                    self.filter_focus = true;
                    return true;
                }
                return false;
            }
            return self.set_active_tab(self.active_tab + 1);
        }
        if self.filter_focus {
            self.filter_focus = false;
            return true;
        }
        if self.active_tab == 0 {
            return false;
        }
        self.set_active_tab(self.active_tab - 1)
    }

    /// 焦点是否停在标签条末尾的「筛选」上。
    #[must_use]
    pub fn filter_focus(&self) -> bool {
        self.filter_focus
    }

    /// 当前分类标签（`active_tab > 0`）对应的分类名。
    #[must_use]
    pub fn active_category(&self) -> Option<&str> {
        self.active_tab
            .checked_sub(1)
            .and_then(|index| self.categories.get(index))
            .map(String::as_str)
    }

    /// 第 `shelf` 个货架第 `index` 张海报封面是否已加载。
    #[must_use]
    pub fn shelf_cover_loaded(&self, shelf: usize, index: usize) -> bool {
        self.shelf_covers
            .get(shelf)
            .and_then(|covers| covers.get(index))
            .is_some_and(Option::is_some)
    }

    /// 全部货架的扁平条目数。
    #[must_use]
    pub fn poster_count(&self) -> usize {
        flat_len(&self.shelves)
    }

    /// 向下：到下一个货架同一列；没有下一行返回 `false`。
    pub fn move_down(&mut self) -> bool {
        let Some(flat) = self.cursor.selected() else {
            if self.poster_count() == 0 {
                return false;
            }
            self.cursor.reset(self.poster_count());
            return true;
        };
        let Some((shelf, column)) = self.flat_position(flat) else {
            return false;
        };
        let Some(next) = self.shelves.get(shelf + 1) else {
            return false;
        };
        if next.items.is_empty() {
            return false;
        }
        let target = self.shelf_offset(shelf + 1) + column.min(next.items.len() - 1);
        self.cursor.select(target)
    }

    /// 向上：到上一个货架同一列；已在首行返回 `false`（电视据此进入顶部菜单）。
    pub fn move_up(&mut self) -> bool {
        let Some(flat) = self.cursor.selected() else {
            return false;
        };
        let Some((shelf, column)) = self.flat_position(flat) else {
            return false;
        };
        if shelf == 0 {
            return false;
        }
        let Some(prev) = self.shelves.get(shelf - 1) else {
            return false;
        };
        if prev.items.is_empty() {
            return false;
        }
        let target = self.shelf_offset(shelf - 1) + column.min(prev.items.len() - 1);
        self.cursor.select(target)
    }

    /// 向左：同一货架上一张；货架首张不动作。
    pub fn move_left(&mut self) -> bool {
        let Some(flat) = self.cursor.selected() else {
            return false;
        };
        let Some((shelf, column)) = self.flat_position(flat) else {
            return false;
        };
        if column == 0 {
            return false;
        }
        self.cursor.select(self.shelf_offset(shelf) + column - 1)
    }

    /// 向右：同一货架下一张；货架末张不动作。
    pub fn move_right(&mut self) -> bool {
        let Some(flat) = self.cursor.selected() else {
            return false;
        };
        let Some((shelf, column)) = self.flat_position(flat) else {
            return false;
        };
        let len = self.shelves.get(shelf).map_or(0, |shelf| shelf.items.len());
        if column + 1 >= len {
            return false;
        }
        self.cursor.select(self.shelf_offset(shelf) + column + 1)
    }

    /// 点击选中第 `index` 张海报（扁平下标）；越界返回 `false`。
    pub fn select(&mut self, index: usize) -> bool {
        self.cursor.select(index)
    }

    /// 当前选中海报的扁平下标。
    #[must_use]
    pub fn selected_poster(&self) -> Option<usize> {
        self.cursor.selected()
    }

    /// 当前选中项的滚动锚点键：标签条聚焦时是当前标签，否则是当前货架海报。
    #[must_use]
    pub fn selection_key(&self) -> Option<String> {
        if self.tab_focus {
            if self.filter_focus {
                return Some("home-filters".to_owned());
            }
            return Some(format!("home-tab-{}", self.active_tab));
        }
        self.cursor
            .selected()
            .map(|index| format!("home-poster-{index}"))
    }

    /// 扁平下标所在的（货架，列）。
    fn flat_position(&self, flat: usize) -> Option<(usize, usize)> {
        let mut offset = 0;
        for (shelf, entry) in self.shelves.iter().enumerate() {
            if flat < offset + entry.items.len() {
                return Some((shelf, flat - offset));
            }
            offset += entry.items.len();
        }
        None
    }

    /// 第 `shelf` 个货架第一张海报的扁平下标。
    fn shelf_offset(&self, shelf: usize) -> usize {
        self.shelves
            .iter()
            .take(shelf)
            .map(|entry| entry.items.len())
            .sum()
    }

    /// 搜索框是否已滚出视口。
    #[must_use]
    pub fn search_hidden(&self) -> bool {
        self.search_hidden
    }

    /// 记录搜索框是否已滚出视口；返回值表示状态是否发生变化。
    pub fn set_search_hidden(&mut self, hidden: bool) -> bool {
        let changed = self.search_hidden != hidden;
        self.search_hidden = hidden;
        changed
    }

    /// 首页内容顺序：搜索 → 分类标签 → 继续观看 → 推荐货架；切到分类标签时，内容区换成分类网格。
    ///
    /// 桌面/手机由侧栏或底部导航承载直播/我的，首页只呈现内容；
    /// 电视等无实体键盘的大屏没有可点的侧栏，顶部保留一排方向键可达的入口。
    ///
    /// `site` 是当前片源名：页头标题显示它并承接切源入口，`None` 时回落「首页」。
    #[must_use]
    pub fn view(
        &self,
        theme: &pholix_ui::Theme,
        menu: Option<usize>,
        category: Option<El>,
        site: Option<&str>,
    ) -> El {
        self.view_inner::<()>(theme, menu, category, site, None)
    }

    /// 与 [`Self::view`] 相同，另在搜索框滚入/滚出视口时回调宿主状态：
    /// 首页据此在搜索框不可见时把搜索快捷图标放到页头「收藏」左侧，可见时隐藏。
    #[must_use]
    pub fn view_observed<S: 'static>(
        &self,
        theme: &pholix_ui::Theme,
        menu: Option<usize>,
        category: Option<El>,
        site: Option<&str>,
        on_search_visibility: impl Fn(&mut S, bool, &mut rune::Tx) + 'static,
    ) -> El {
        self.view_inner(
            theme,
            menu,
            category,
            site,
            Some(Box::new(on_search_visibility)),
        )
    }

    fn view_inner<S: 'static>(
        &self,
        theme: &pholix_ui::Theme,
        menu: Option<usize>,
        category: Option<El>,
        site: Option<&str>,
        on_search_visibility: Option<SearchVisibilityObserver<S>>,
    ) -> El {
        let pal = theme.tv();
        let leanback = pholix_ui::responsive::uses_leanback_nav();
        let mut rows = col().w_full().gap(16.0);
        if leanback {
            rows = rows.child(menu_bar(theme, menu));
        }
        let has_content = !self.shelves.is_empty() || !self.history.is_empty();
        if !leanback && !self.source_loading && (has_content || !self.sites.is_empty()) {
            let search = search_entry(theme);
            let search = if let Some(observe) = on_search_visibility {
                search.on_intersection(
                    rune::IntersectionSpec::new(),
                    move |state: &mut S, entry: rune::IntersectionEntry, tx: &mut rune::Tx| {
                        observe(state, entry.is_intersecting, tx);
                    },
                )
            } else {
                search
            };
            rows = rows.child(search);
        }
        if !self.source_loading && !self.categories.is_empty() {
            rows = rows.child(self.tab_strip(theme));
        }
        if self.active_tab > 0 {
            rows = rows.child(category.unwrap_or_else(|| {
                loading_block(
                    theme,
                    "home-category-loading",
                    pholix_ui::t!("home.category_loading"),
                )
            }));
        } else {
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
            // 电视顶部入口条或分类标签条聚焦时，货架里的海报不再同时描焦点框，避免一屏两个焦点。
            let show_poster_selection = menu.is_none() && !self.tab_focus;
            for (index, shelf) in self.shelves.iter().enumerate() {
                rows = rows
                    .child(pholix_ui::section_header(
                        &format!("home-shelf-title-{index}"),
                        &shelf.title,
                        None,
                        theme,
                    ))
                    .child(shelf_row(self, theme, index, show_poster_selection));
            }
            if self.source_loading {
                rows = rows.child(loading_block(
                    theme,
                    "home-source-loading",
                    pholix_ui::t!("home.source_loading"),
                ));
            } else if self.feed_loading && self.shelves.is_empty() {
                rows = rows.child(loading_block(
                    theme,
                    "home-feed-loading",
                    pholix_ui::t!("home.feed_loading"),
                ));
            } else if self.sites.is_empty() {
                rows = rows.child(self.empty_view(theme, "home-empty", false));
            } else if self.shelves.is_empty() {
                // 有历史但推荐为空时也要给原因：否则整页只剩「继续观看」，用户看不到为什么没有内容。
                // 历史区仍是可见入口，所以这里用只讲原因的紧凑块，不重复整页空态的主/次操作按钮。
                rows = rows.child(self.empty_view(theme, "home-empty-feed", true));
            }
        }
        // 电视没有系统状态栏，页头补一个时钟；桌面/手机的系统已经显示时间，不重复。
        // 手机页头右上角放「收藏 / 历史」快捷入口：把最常用的两个内容入口从「我的」提到一触可达。
        let compact = pholix_ui::responsive::current().uses_bottom_nav();
        let trailing = if leanback {
            self.clock.as_ref().map(|clock| {
                text(clock.clone())
                    .key("home-clock")
                    .font(rune::TextStyle::new(20.0, 600.0))
                    .color(pal.ink)
            })
        } else if compact {
            Some(header_shortcuts(theme, self.search_hidden))
        } else {
            None
        };
        // 桌面侧栏已经展示品牌标志与名称；页头只在没有侧栏的手机与电视保留标志，避免同一屏出现两次品牌。
        let rail = !leanback && !compact;
        let logo = if rail { None } else { self.logo.as_ref() };
        let title = header_title(site);
        pholix_ui::page_with_toolbar_titled(
            theme,
            logo,
            &title,
            Some(pholix_ui::Tap::HomeScope),
            trailing,
            rows,
            self.wall.as_ref(),
        )
    }

    /// 分类标签条：「推荐」+ 聚合自各片源的分类；当前标签用主色胶囊高亮，键盘聚焦时外圈描边。
    fn tab_strip(&self, theme: &pholix_ui::Theme) -> El {
        let mut strip = row().key("home-tabs").w_full().gap(4.0).scroll_x();
        let recommend = pholix_ui::t!("home.tab_recommend");
        strip = strip.child(home_tab(
            recommend,
            self.active_tab == 0,
            self.tab_focus && self.active_tab == 0,
            "home-tab-0".to_owned(),
            theme,
            pholix_ui::Tap::HomeTab(0),
        ));
        for (index, category) in self.categories.iter().enumerate() {
            let tab = index + 1;
            strip = strip.child(home_tab(
                category,
                self.active_tab == tab,
                self.tab_focus && self.active_tab == tab,
                format!("home-tab-{tab}"),
                theme,
                pholix_ui::Tap::HomeTab(tab),
            ));
        }
        // 当前分类带筛选条件：末尾一颗「筛选」，生效中的条件数直接写在按钮上。
        if self.filters_available > 0 {
            let label = if self.filters_active > 0 {
                pholix_ui::tf!("home.filters_count", ("count", &self.filters_active))
            } else {
                pholix_ui::t!("home.filters").to_owned()
            };
            strip = strip.child(home_tab(
                &label,
                false,
                self.tab_focus && self.filter_focus,
                "home-filters".to_owned(),
                theme,
                pholix_ui::Tap::HomeFilters,
            ));
        }
        strip
    }

    /// 内容空态：一个主操作（重试），次要入口（导入配置）。
    fn empty_view(&self, theme: &pholix_ui::Theme, key: &str, feed_empty: bool) -> El {
        // 具体原因（内置源为空/连不上）直接当说明，避免「检查网络」+「内置源没有内容」两层重复。
        let reason = self
            .config_error
            .as_deref()
            .map(str::trim)
            .filter(|reason| !reason.is_empty());
        let (title, description): (&str, String) = if feed_empty {
            (
                pholix_ui::t!("home.empty_feed_title"),
                reason
                    .map(summarize_reason)
                    .unwrap_or_else(|| pholix_ui::t!("home.empty_feed").to_owned()),
            )
        } else if let Some(reason) = reason {
            (pholix_ui::t!("home.empty_title"), summarize_reason(reason))
        } else {
            (
                pholix_ui::t!("home.empty_title"),
                pholix_ui::t!("home.empty").to_owned(),
            )
        };
        let mut actions = vec![pholix_ui::tap_button_primary(
            pholix_ui::t!("app.retry"),
            format!("{key}-retry"),
            theme,
            pholix_ui::Tap::ReloadConfig,
        )];
        actions.push(pholix_ui::tap_button(
            pholix_ui::t!("home.empty_action_config"),
            format!("{key}-config"),
            theme,
            pholix_ui::Tap::OpenConfigUrl,
        ));
        pholix_ui::empty_state(
            pholix_ui::EmptyState {
                key,
                icon: if feed_empty { "▤" } else { "∅" },
                title,
                description: &description,
                hint: "",
                danger: reason.is_some(),
            },
            actions,
            theme,
        )
    }
}

/// 货架扁平条目总数。
fn flat_len(shelves: &[ShelfPreview]) -> usize {
    shelves.iter().map(|shelf| shelf.items.len()).sum()
}

/// 手机首页页眉的「收藏 / 历史」快捷入口；桌面侧栏与电视页头不重复放置。
/// 搜索框滚出视口时，在「收藏」左侧补一个同样式的裸图标搜索入口；搜索框可见时隐藏，避免重复。
fn header_shortcuts(theme: &pholix_ui::Theme, show_search: bool) -> El {
    let pal = theme.tv();
    let mut shortcuts = row()
        .key("home-shortcuts")
        .items_center()
        // 44pt 触控盒 × 20pt 图标：盒距 0 让相邻图标中心距 44pt（可点热区下限），
        // 图标上下左右各留 12pt 留白，紧凑且互不侵占热区。
        .gap(0.0);
    if show_search {
        shortcuts = shortcuts.child(shortcut_button(
            pholix_ui::t!("search.title"),
            pholix_ui::icons::search(20.0, pal.ink),
            "home-search-shortcut",
            pholix_ui::Tap::OpenSearch,
            theme,
        ));
    }
    shortcuts
        .child(shortcut_button(
            pholix_ui::t!("me.favorites"),
            pholix_ui::icons::star_at(false, pal.ink, 20.0),
            "home-favorites",
            pholix_ui::Tap::OpenFavorites,
            theme,
        ))
        .child(shortcut_button(
            pholix_ui::t!("me.history"),
            pholix_ui::icons::history(20.0, pal.ink),
            "home-history",
            pholix_ui::Tap::OpenHistory,
            theme,
        ))
}

fn shortcut_button(
    label: &str,
    icon: El,
    key: &str,
    tap: pholix_ui::Tap,
    theme: &pholix_ui::Theme,
) -> El {
    let pal = theme.tv();
    // 裸图标：44pt 触控热区，只在悬停/按下时出现圆形软底，不抢页头标题与品牌。
    el().key(key.to_owned())
        .w(pholix_ui::tv::TOUCH_MIN)
        .h(pholix_ui::tv::TOUCH_MIN)
        .radius(pholix_ui::tv::TOUCH_MIN / 2.0)
        .hover(pal.fill_normal)
        .press(pal.fill_active)
        .press_scale(pholix_ui::tv::PRESS_SCALE_ICON)
        .center()
        .role("button")
        .label(label.to_owned())
        .help(label.to_owned())
        .child(icon)
        .on_press(theme.press(tap))
}

/// 首页第一动作行：整行搜索入口（找片名）；矢量放大镜 + 右侧可点击暗示。
fn search_entry(theme: &pholix_ui::Theme) -> El {
    let pal = theme.tv();
    el().key("home-search")
        .w_full()
        .max_w(840.0)
        .h(52.0)
        .px(16.0)
        .gap(12.0)
        .items_center()
        .radius(pholix_ui::tv::RADIUS_CARD)
        .continuous_corners()
        .fill(pal.fill_normal)
        .hover(pal.fill_hover)
        .hover_border(pal.stroke_focus.alpha(0.5))
        .press_scale(pholix_ui::tv::PRESS_SCALE_SURFACE)
        .border(1.0, pal.stroke_control)
        .role("button")
        // 可见文案包含占位文案与右侧「搜索」提示，无障碍名称需覆盖两者（WCAG 2.5.3）。
        .label(format!(
            "{} {}",
            pholix_ui::t!("home.search_placeholder"),
            pholix_ui::t!("search.title")
        ))
        .child(pholix_ui::icons::search(19.0, pal.ink_muted))
        .child(
            text(pholix_ui::t!("home.search_placeholder"))
                .font(pholix_ui::tv::body_style())
                .color(pal.ink_muted)
                .grow(1.0)
                .max_lines(1),
        )
        .child(
            el().h(32.0)
                .px(12.0)
                .radius(15.0)
                .fill(pal.fill_focus)
                .center()
                .child(
                    text(pholix_ui::t!("search.title"))
                        .font(rune::TextStyle::new(12.5, 600.0))
                        .color(pal.ink_muted)
                        .max_lines(1),
                ),
        )
        .on_press(theme.press(pholix_ui::Tap::OpenSearch))
}

/// 空态说明只留一条：多站点失败被 `" · "` 拼成一整段时，全贴进页面会把版面淹掉。
///
/// 一条错误照原样返回；多条时给首条（超长截断）加「共 N 条」，全量仍在插件日志里。
#[must_use]
pub fn summarize_reason(reason: &str) -> String {
    const LIMIT: usize = 120;
    const JOINER: &str = " · ";
    let mut segments = reason.split(JOINER);
    let first = segments.next().unwrap_or_default().trim();
    let rest: Vec<&str> = segments
        .filter(|segment| !segment.trim().is_empty())
        .collect();
    let mut summary = if first.chars().count() <= LIMIT {
        first.to_owned()
    } else {
        let mut truncated: String = first.chars().take(LIMIT).collect();
        truncated.push('…');
        truncated
    };
    if !rest.is_empty() {
        summary.push_str(&format!(
            "（共 {} 条，详见插件日志）",
            rest.len() + usize::from(!first.is_empty())
        ));
    }
    summary
}

/// 首页页头标题就是首页的范围：选了片源显示片源名，否则「全部片源」；工具栏自带的箭头说明它点得开。
#[must_use]
pub fn header_title(site: Option<&str>) -> String {
    site.map(str::trim)
        .filter(|name| !name.is_empty())
        .map_or_else(|| pholix_ui::t!("home.scope_all").to_owned(), str::to_owned)
}

/// 分类标签：选中为主色胶囊，未选中为呼吸态文字；键盘/遥控聚焦时加焦点描边。
fn home_tab(
    label: &str,
    selected: bool,
    focused: bool,
    key: String,
    theme: &pholix_ui::Theme,
    tap: pholix_ui::Tap,
) -> El {
    let pal = theme.tv();
    el().key(key)
        .h(36.0)
        .px(16.0)
        .radius(pholix_ui::tv::RADIUS_PILL)
        .hit_slop(pholix_ui::tv::touch_slop(36.0))
        .fill(if selected {
            pal.primary
        } else {
            rune::Color::TRANSPARENT
        })
        .hover(if selected {
            rune::Color::WHITE.alpha(0.12)
        } else {
            pal.fill_hover
        })
        .press_scale(pholix_ui::tv::PRESS_SCALE_SOFT)
        .border(
            if focused {
                pholix_ui::tv::FOCUS_STROKE
            } else if selected {
                1.0
            } else {
                0.0
            },
            if focused {
                pal.stroke_focus
            } else {
                pal.primary
            },
        )
        .center()
        .role("button")
        .label(label.to_owned())
        .child(
            text(label.to_owned())
                .font(rune::TextStyle::new(
                    pholix_ui::tv::TYPE_LABEL - 1.0,
                    if selected { 600.0 } else { 500.0 },
                ))
                .color(if selected {
                    pal.on_primary
                } else {
                    pal.ink_muted
                })
                .max_lines(1),
        )
        .on_press(theme.press(tap))
}

/// 最近观看横条：横向滚动；点卡片进详情，点角标直接续播点角标直接续播。
fn history_strip(state: &HomeState, theme: &pholix_ui::Theme) -> El {
    let mut strip = row().key("home-history").w_full().gap(16.0).scroll_x();
    for (index, item) in state.history.iter().enumerate() {
        strip = strip.child(pholix_ui::resume_card(
            pholix_ui::ResumeCard {
                title: &item.name,
                subtitle: &item.remark,
                progress: item.progress,
                site: None,
                time: None,
                cover: state.history_covers.get(index).and_then(Option::as_ref),
                width: None,
                delete: None,
            },
            false,
            format!("home-history-{index}"),
            theme,
            pholix_ui::Tap::HomeHistory(index),
            pholix_ui::Tap::HomeHistoryResume(index),
        ));
    }
    strip
}

/// 货架海报的作品键：与详情/历史/收藏共用 `work_key`（片名归一化 + 年份）。
fn poster_work_key(poster: &PosterPreview) -> String {
    pholix_core::browse::work_key(&pholix_core::model::Vod {
        vod_name: poster.name.clone(),
        vod_year: poster.year.clone(),
        ..pholix_core::model::Vod::default()
    })
}

/// 推荐货架：横向滚动的海报行，室内焦点由扁平海报下标决定。
fn shelf_row(
    state: &HomeState,
    theme: &pholix_ui::Theme,
    shelf_index: usize,
    show_selection: bool,
) -> El {
    let mut strip = row()
        .key(format!("home-shelf-{shelf_index}"))
        .w_full()
        .gap(16.0)
        .scroll_x();
    let base: usize = state
        .shelves
        .iter()
        .take(shelf_index)
        .map(|shelf| shelf.items.len())
        .sum();
    let Some(shelf) = state.shelves.get(shelf_index) else {
        return strip;
    };
    for (item_index, poster) in shelf.items.iter().enumerate() {
        let flat = base + item_index;
        let favorite = state.favorites.contains(&poster_work_key(poster));
        strip = strip.child(pholix_ui::vod_card(
            pholix_ui::PosterCard {
                title: &poster.name,
                remark: Some(&poster.remark),
                year: (!poster.year.is_empty()).then_some(poster.year.as_str()),
                site: None,
                time: None,
                cover: state
                    .shelf_covers
                    .get(shelf_index)
                    .and_then(|covers| covers.get(item_index))
                    .and_then(Option::as_ref),
                delete: None,
                favorite: Some(favorite),
                favorite_tap: Some(pholix_ui::Tap::CardFavorite(flat)),
                long_press: Some(pholix_ui::Tap::GlobalSearch(flat)),
                play_tap: Some(pholix_ui::Tap::CardPlay(flat)),
            },
            show_selection && Some(flat) == state.cursor.selected(),
            format!("home-poster-{flat}"),
            theme,
            pholix_ui::Tap::HomePoster(flat),
        ));
    }
    strip
}

/// 加载中占位：居中 spinner + 一句可读状态。
fn loading_block(theme: &pholix_ui::Theme, key: &str, message: &str) -> El {
    let pal = theme.tv();
    col()
        .key(key)
        .w_full()
        .items_center()
        .gap(16.0)
        .pt(64.0)
        .child(pholix_ui::loading_indicator(theme))
        .child(
            text(message.to_owned())
                .key(format!("{key}-text"))
                .w_full()
                .font(pholix_ui::tv::label_style())
                .color(pal.ink_muted)
                .align(rune::Align::Center),
        )
}

/// 电视/大屏的唯一顶层入口条：片源 / 搜索 / 直播 / 我的；方向键移动，向下回到货架。
fn menu_bar(theme: &pholix_ui::Theme, menu: Option<usize>) -> El {
    let labels = [
        pholix_ui::t!("home.menu_scope"),
        pholix_ui::t!("home.menu_search"),
        pholix_ui::t!("home.menu_live"),
        pholix_ui::t!("home.menu_me"),
    ];
    let mut bar = row().key("home-menu").w_full().gap(12.0);
    for (index, label) in labels.into_iter().enumerate() {
        bar = bar.child(pholix_ui::leanback_tab(
            label,
            menu == Some(index),
            format!("home-menu-{index}"),
            theme,
            pholix_ui::Tap::HomeMenu(index),
        ));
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

    fn poster(name: &str, remark: &str) -> PosterPreview {
        PosterPreview {
            name: name.to_owned(),
            remark: remark.to_owned(),
            year: String::new(),
        }
    }

    fn shelves() -> Vec<ShelfPreview> {
        vec![
            ShelfPreview {
                title: "电影".to_owned(),
                items: vec![poster("甲", "HD"), poster("乙", "")],
            },
            ShelfPreview {
                title: "剧集".to_owned(),
                items: vec![poster("丙", "全 20 集"), poster("丁", ""), poster("戊", "")],
            },
        ]
    }

    fn render(
        state: &(HomeState, pholix_ui::Taps),
        _cx: &mut rune::Cx<(HomeState, pholix_ui::Taps)>,
    ) -> El {
        let category = (state.0.active_tab() > 0).then(|| {
            el().key("home-category-body")
                .w_full()
                .child(text("分类内容"))
        });
        state
            .0
            .view(&pholix_ui::Theme::new(true, &state.1), None, category, None)
    }

    /// 页头标题就是首页的范围：选了片源显示片源名，否则「全部片源」；末尾的箭头说明它点得开。
    #[test]
    fn header_title_shows_the_active_source() {
        assert_eq!(header_title(Some("玩偶哥哥")), "玩偶哥哥");
        let fallback = pholix_ui::t!("home.scope_all");
        assert_eq!(header_title(Some("   ")), fallback, "空白源名回落");
        assert_eq!(header_title(None), fallback);
    }

    /// 页头标题就是范围入口：点标题发 `HomeScope`，打开范围抽屉。
    #[test]
    fn tapping_the_page_title_opens_the_source_picker() {
        let state = (HomeState::new(vec![site("a", "A")]), pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(
            state,
            |state: &(HomeState, pholix_ui::Taps),
             _cx: &mut rune::Cx<(HomeState, pholix_ui::Taps)>| {
                let category = (state.0.active_tab() > 0).then(|| {
                    el().key("home-category-body")
                        .w_full()
                        .child(text("分类内容"))
                });
                state.0.view(
                    &pholix_ui::Theme::new(true, &state.1),
                    None,
                    category,
                    Some("玩偶哥哥"),
                )
            },
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("page-title-row").is_some(), "有源名时标题是入口");
        rt.click("page-title-row");
        assert_eq!(
            rt.state.1.drain(),
            vec![pholix_ui::Tap::HomeScope],
            "点标题就是切源"
        );
    }

    #[test]
    fn hidden_sites_stay_out_of_the_site_list() {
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
    }

    #[test]
    fn poster_cursor_moves_within_and_across_shelves() {
        let mut state = HomeState::new(vec![site("a", "A")]);
        state.set_shelves(shelves());
        assert_eq!(state.selected_poster(), Some(0));
        assert!(state.move_right());
        assert_eq!(state.selected_poster(), Some(1));
        assert!(!state.move_right(), "货架末张不再向右");
        assert!(state.move_down());
        assert_eq!(state.selected_poster(), Some(3), "下一货架同列（第二列）");
        assert!(state.move_right());
        assert_eq!(state.selected_poster(), Some(4));
        assert!(state.move_up());
        assert_eq!(state.selected_poster(), Some(1));
        assert!(!state.move_up(), "首行向上交给电视顶部菜单");
        assert!(state.move_left());
        assert_eq!(state.selected_poster(), Some(0));
        assert!(!state.move_left());
        assert_eq!(state.selection_key().as_deref(), Some("home-poster-0"));
    }

    #[test]
    fn shelves_replace_resets_covers_and_clamps_cursor() {
        let mut state = HomeState::new(vec![site("a", "A")]);
        state.set_shelves(shelves());
        assert!(state.select(4));
        // 空封面槽随换批重置；焦点夹到新范围内。
        state.set_shelves(vec![ShelfPreview {
            title: "电影".to_owned(),
            items: vec![poster("新片", "")],
        }]);
        assert_eq!(state.selected_poster(), Some(0));
        assert_eq!(state.shelves().len(), 1);
        assert_eq!(state.shelves()[0].items.len(), 1);
    }

    #[test]
    fn empty_state_offers_retry_and_config_actions() {
        let mut home = HomeState::new(Vec::new());
        home.set_config_error(Some("解析失败".to_owned()));
        assert_eq!(home.config_error(), Some("解析失败"));
        let state = (home, pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(state, render, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("home-empty").is_some());
        assert!(rt.find("home-empty-title").is_some());
        assert!(
            rt.find("home-search").is_none(),
            "没有片源时搜索入口没有意义"
        );
        assert!(rt.find("home-empty-retry").is_some());
        rt.click("home-empty-retry");
        assert_eq!(rt.state.1.drain(), vec![pholix_ui::Tap::ReloadConfig]);
        rt.click("home-empty-config");
        assert_eq!(rt.state.1.drain(), vec![pholix_ui::Tap::OpenConfigUrl]);
        assert!(
            rt.find("home-empty-paste").is_none(),
            "空态只留一个主操作和一个次要入口，剪贴板导入在配置地址页"
        );
    }

    #[test]
    fn source_loading_shows_status_instead_of_empty_state() {
        let mut home = HomeState::new(Vec::new());
        home.set_source_loading(true);
        let state = (home, pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(state, render, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("home-source-loading").is_some());
        assert!(rt.find("home-empty").is_none());
    }

    #[test]
    fn shelves_render_posters_and_emit_poster_tap() {
        let mut home = HomeState::new(vec![site("a", "A")]);
        home.set_shelves(shelves());
        let state = (home, pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(state, render, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("home-shelf-title-0").is_some());
        assert!(rt.find("home-shelf-0").is_some());
        assert!(rt.find("home-poster-0").is_some());
        assert!(rt.find("home-poster-4").is_some());
        assert!(
            rt.find("home-manage-sources").is_none(),
            "首页不再出现片源管理入口"
        );
        rt.click("home-poster-3");
        assert_eq!(rt.state.1.drain(), vec![pholix_ui::Tap::HomePoster(3)]);
    }

    #[test]
    fn feed_loading_shows_status_until_shelves_arrive() {
        let mut home = HomeState::new(vec![site("a", "A")]);
        home.set_feed_loading(true);
        let state = (home, pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(state, render, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("home-feed-loading").is_some());
        assert!(rt.find("home-empty").is_none());
        assert!(rt.find("home-empty-feed").is_none());
    }

    #[test]
    fn configured_sources_with_no_picks_show_feed_empty_state() {
        let mut home = HomeState::new(vec![site("a", "A")]);
        home.set_feed_loading(false);
        let state = (home, pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(state, render, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("home-empty-feed").is_some());
        assert!(rt.find("home-empty-feed-retry").is_some());
        rt.click("home-empty-feed-retry");
        assert_eq!(rt.state.1.drain(), vec![pholix_ui::Tap::ReloadConfig]);
    }

    #[test]
    fn summarize_reason_keeps_one_error_and_counts_the_rest() {
        assert_eq!(summarize_reason("解析失败"), "解析失败");
        assert_eq!(summarize_reason("  解析失败  "), "解析失败");
        let joined = format!(
            "{}{JOINER}{}{JOINER}{}",
            "A：Java 插件加载失败：受加固壳保护",
            "B：Java 插件加载失败：受加固壳保护",
            "C：Java 插件加载失败：受加固壳保护",
            JOINER = " · "
        );
        let summary = summarize_reason(&joined);
        assert!(
            summary.starts_with("A：Java 插件加载失败"),
            "只留首条：{summary}"
        );
        assert!(summary.contains("共 3 条"), "要说明还有多少条：{summary}");
        assert!(
            summary.chars().count() < joined.chars().count(),
            "汇总必须比原始拼接短"
        );
    }

    #[test]
    fn summarize_reason_truncates_a_single_overlong_message() {
        let long = "路".repeat(400);
        let summary = summarize_reason(&long);
        assert_eq!(summary.chars().count(), 121, "120 字 + 省略号");
        assert!(summary.ends_with('…'));
    }

    #[test]
    fn feed_empty_state_still_explains_itself_when_history_is_present() {
        let mut home = HomeState::new(vec![site("a", "A")]);
        home.set_feed_loading(false);
        home.set_config_error(Some("饭太硬：受加固壳保护".to_owned()));
        home.set_history(vec![HistoryPreview {
            name: "示例影片".to_owned(),
            remark: "第2集 · 剩余 12 分钟".to_owned(),
            progress: 0.35,
        }]);
        let state = (home, pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(state, render, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("home-history-0").is_some(), "历史入口保留");
        assert!(
            rt.find("home-empty-feed").is_some(),
            "推荐为空即使有历史也要给出原因"
        );
        let elements = rt.elements();
        let texts: Vec<&str> = elements
            .iter()
            .filter_map(|element| element.text.as_deref())
            .collect();
        assert!(
            texts.iter().any(|text| text.contains("受加固壳保护")),
            "空态说明要重复站点报错原文，实际：{texts:?}"
        );
    }

    #[test]
    fn feed_empty_state_shows_the_site_error_instead_of_generic_hint() {
        let mut home = HomeState::new(vec![site("a", "A")]);
        home.set_feed_loading(false);
        home.set_config_error(Some(
            "饭太硬：Java 插件加载失败：ClassNotFoundException".to_owned(),
        ));
        let state = (home, pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(state, render, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        let elements = rt.elements();
        let texts: Vec<&str> = elements
            .iter()
            .filter_map(|element| element.text.as_deref())
            .collect();
        assert!(
            texts
                .iter()
                .any(|text| text.contains("ClassNotFoundException")),
            "空态说明要带上站点报错，实际：{texts:?}"
        );
    }

    #[test]
    fn search_entry_renders_and_emits_open_search() {
        let state = (HomeState::new(vec![site("a", "A")]), pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(state, render, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("home-search").is_some());
        rt.click("home-search");
        assert_eq!(rt.state.1.drain(), vec![pholix_ui::Tap::OpenSearch]);
        assert!(
            rt.find("home-categories").is_none(),
            "分类不再占独立按钮，而是标签条"
        );
        assert!(
            rt.find("home-tabs").is_none(),
            "没有分类数据时不渲染空标签条"
        );
    }

    #[test]
    fn category_tabs_switch_and_render_the_category_body() {
        let mut home = HomeState::new(vec![site("a", "A")]);
        home.set_shelves(shelves());
        home.set_categories(vec!["电影".to_owned(), "剧集".to_owned()]);
        assert_eq!(home.categories(), ["电影", "剧集"]);
        let state = (home, pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(state, render, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("home-tabs").is_some());
        assert!(rt.find("home-tab-0").is_some());
        assert!(rt.find("home-tab-2").is_some());
        assert!(rt.find("home-poster-0").is_some(), "默认停在推荐");
        rt.click("home-tab-1");
        assert_eq!(rt.state.1.drain(), vec![pholix_ui::Tap::HomeTab(1)]);
        assert!(rt.state.0.set_active_tab(1));
        rt.invalidate();
        rt.frame(0.1);
        assert!(
            rt.find("home-category-body").is_some(),
            "分类标签显示分类内容"
        );
        assert!(rt.find("home-poster-0").is_none(), "推荐货架让位给分类网格");
        assert_eq!(rt.state.0.active_category(), Some("电影"));
    }

    #[test]
    fn tab_focus_moves_within_bounds_and_clamps_when_categories_shrink() {
        let mut home = HomeState::new(vec![site("a", "A")]);
        home.set_categories(vec!["电影".to_owned(), "剧集".to_owned()]);
        assert!(!home.tab_focus());
        assert!(home.set_tab_focus(true));
        assert!(!home.move_tab(false), "已在首个标签不再左移");
        assert!(home.move_tab(true));
        assert_eq!(home.active_tab(), 1);
        assert_eq!(home.selection_key().as_deref(), Some("home-tab-1"));
        assert!(home.move_tab(true));
        assert_eq!(home.active_tab(), 2);
        assert!(!home.move_tab(true), "已在末个标签不再右移");
        home.set_categories(vec!["电影".to_owned()]);
        assert_eq!(home.active_tab(), 0, "分类减少后回到推荐");
        home.set_categories(Vec::new());
        assert!(!home.tab_focus(), "没有分类时退出标签条");
        assert!(!home.set_tab_focus(true));
    }

    #[test]
    fn home_view_hides_engineering_copy() {
        let mut home = HomeState::new(vec![site("a", "A")]);
        home.set_shelves(shelves());
        home.set_skipped_sites(3);
        home.set_skipped_breakdown(2, 1);
        let state = (home, pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(state, render, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("home-skipped").is_none());
        assert!(rt.find("home-manage-sources").is_none());
        assert!(rt.find("home-help").is_none());
    }

    #[test]
    fn history_strip_renders_and_desktop_hides_the_tv_clock() {
        let mut home = HomeState::new(vec![site("a", "A")]);
        home.freeze_clock();
        home.set_history(vec![HistoryPreview {
            name: "示例影片".to_owned(),
            remark: "第2集 · 剩余 12 分钟".to_owned(),
            progress: 0.35,
        }]);
        assert_eq!(home.clock(), Some("09:20"));
        assert!(home.clock_frozen());
        let state = (home, pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(state, render, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("home-clock").is_none(), "桌面页头不重复系统时钟");
        assert!(rt.find("home-history-title").is_some());
        assert!(rt.find("home-history-0").is_some());
        assert!(rt.find("home-history-0-play").is_some(), "角标是独立目标");
        rt.click("home-history-0-play");
        assert_eq!(
            rt.state.1.drain(),
            vec![pholix_ui::Tap::HomeHistoryResume(0)],
            "点角标直接续播"
        );
        // 角标之外的卡面（这里取卡片偏下一侧）进详情页。
        let (x, y) = rt.find("home-history-0").expect("卡片可定位");
        rt.pointer_down(x, y + 50.0);
        rt.frame(0.1);
        rt.pointer_up(x, y + 50.0);
        rt.frame(0.05);
        assert_eq!(
            rt.state.1.drain(),
            vec![pholix_ui::Tap::HomeHistory(0)],
            "点卡面进详情"
        );
    }

    #[test]
    fn compact_header_offers_favorites_and_history_shortcuts() {
        let state = (HomeState::new(vec![site("a", "A")]), pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(state, render, (390.0, 844.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        for key in ["home-shortcuts", "home-favorites", "home-history"] {
            assert!(rt.find(key).is_some(), "{key} 应在手机页头");
        }
        rt.click("home-history");
        assert_eq!(rt.state.1.drain(), vec![pholix_ui::Tap::OpenHistory]);
        rt.click("home-favorites");
        assert_eq!(rt.state.1.drain(), vec![pholix_ui::Tap::OpenFavorites]);

        let desktop = (HomeState::new(vec![site("a", "A")]), pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(desktop, render, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("home-shortcuts").is_none(), "桌面侧栏不重复放入口");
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
            remark: "第2集 · 剩余 12 分钟".to_owned(),
            progress: 0.35,
        }]);
        let cover = rune::ImageCache::new(Arc::new(|| {})).load(PNG);
        assert!(home.set_history_cover(0, cover));
        assert!(!home.set_history_cover(1, rune::ImageCache::new(Arc::new(|| {})).load(PNG)));
    }

    #[test]
    fn shelf_covers_follow_slot_indexes() {
        use std::sync::Arc;
        const PNG: &[u8] = &[
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 1, 0, 0, 0, 1, 8, 4, 0, 0, 0, 181, 28, 12, 2,
            0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 100, 248, 15, 0, 1, 5, 1, 1, 39, 24, 227,
            102, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
        ];
        let mut home = HomeState::new(Vec::new());
        home.set_shelves(shelves());
        let cover = rune::ImageCache::new(Arc::new(|| {})).load(PNG);
        assert!(home.set_shelf_cover(1, 2, cover));
        assert!(!home.set_shelf_cover(2, 0, rune::ImageCache::new(Arc::new(|| {})).load(PNG)));
    }
}
