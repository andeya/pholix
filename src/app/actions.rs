//! 搜索、收藏与历史：把页面动作落到本地库与源。

use super::*;

impl AppState {
    /// 删除历史或收藏的当前项：第一次触发只进入确认态，第二次才真正删除。
    pub(crate) fn delete_selected(&mut self) -> bool {
        match self.screen {
            Screen::History => {
                let Some(key) = self
                    .history_state
                    .as_ref()
                    .and_then(HistoryState::selected)
                    .map(|record| record.key.clone())
                else {
                    return false;
                };
                let armed = self
                    .history_state
                    .as_ref()
                    .is_some_and(|state| state.delete_pending.as_deref() == Some(key.as_str()));
                if !armed {
                    if let Some(state) = self.history_state.as_mut() {
                        state.delete_pending = Some(key);
                    }
                    return true;
                }
                let Some(index) = self
                    .history_state
                    .as_ref()
                    .and_then(HistoryState::selected_position)
                else {
                    return false;
                };
                self.delete_history_at(index)
            }
            Screen::Favorites => {
                let Some(key) = self
                    .favorites_state
                    .as_ref()
                    .and_then(FavoritesState::selected)
                    .map(|record| record.key.clone())
                else {
                    return false;
                };
                let armed = self
                    .favorites_state
                    .as_ref()
                    .is_some_and(|state| state.delete_pending.as_deref() == Some(key.as_str()));
                if !armed {
                    if let Some(state) = self.favorites_state.as_mut() {
                        state.delete_pending = Some(key);
                    }
                    return true;
                }
                let Some(index) = self
                    .favorites_state
                    .as_ref()
                    .and_then(FavoritesState::selected_position)
                else {
                    return false;
                };
                self.delete_favorite_at(index)
            }
            _ => false,
        }
    }

    /// 清空当前历史或收藏：第一次点击只进入确认态，第二次才真正清空全部。
    pub(crate) fn clear_library(&mut self) -> bool {
        match self.screen {
            Screen::History => {
                let Some(state) = self.history_state.as_mut() else {
                    return false;
                };
                if state.records.is_empty() {
                    return false;
                }
                if !state.clear_armed {
                    state.clear_armed = true;
                    return true;
                }
                self.clear_history_all();
                true
            }
            Screen::Favorites => {
                let Some(state) = self.favorites_state.as_mut() else {
                    return false;
                };
                if state.records.is_empty() {
                    return false;
                }
                if !state.clear_armed {
                    state.clear_armed = true;
                    return true;
                }
                self.clear_favorites_all();
                true
            }
            _ => false,
        }
    }

    /// 清空全部观看历史：清库、丢弃页面状态与在途封面，并刷新首页最近观看。
    pub(crate) fn clear_history_all(&mut self) {
        self.history_db.clear_history();
        self.history_state = None;
        self.reset_covers();
        self.refresh_home_history();
    }

    /// 清空全部收藏：清库、丢弃页面状态与在途封面，并同步各卡片星标。
    pub(crate) fn clear_favorites_all(&mut self) {
        self.history_db.clear_favorites();
        self.favorites_state = None;
        self.reset_covers();
        self.sync_card_favorites();
    }

    /// 行内删除第 `index` 条历史：立即生效，保留最近一次删除供撤销。
    pub(crate) fn delete_history_at(&mut self, index: usize) -> bool {
        let Some((record, index)) = self
            .history_state
            .as_mut()
            .and_then(|state| state.remove_at(index))
        else {
            return false;
        };
        let key = record.key.clone();
        if let Some(state) = self.history_state.as_mut() {
            state.clear_armed = false;
            state.undo = Some(HistoryUndo {
                record,
                index,
                at_ms: now_millis(),
            });
        }
        self.history_db.delete_history(&key);
        self.reset_library_covers();
        true
    }

    /// 行内删除第 `index` 条收藏：立即生效，保留最近一次删除供撤销。
    pub(crate) fn delete_favorite_at(&mut self, index: usize) -> bool {
        let Some((record, index)) = self
            .favorites_state
            .as_mut()
            .and_then(|state| state.remove_at(index))
        else {
            return false;
        };
        let key = record.key.clone();
        if let Some(state) = self.favorites_state.as_mut() {
            state.clear_armed = false;
            state.undo = Some(FavoriteUndo {
                record,
                index,
                at_ms: now_millis(),
            });
        }
        self.history_db.delete_keep(&key);
        self.reset_library_covers();
        self.sync_card_favorites();
        true
    }

    /// 撤销最近一次历史/收藏删除：写回数据库并恢复到原位置。
    pub(crate) fn undo_library_delete(&mut self) -> bool {
        match self.screen {
            Screen::History => {
                let Some(undo) = self
                    .history_state
                    .as_mut()
                    .and_then(|state| state.undo.take())
                else {
                    return false;
                };
                self.history_db.save(&undo.record);
                if let Some(state) = self.history_state.as_mut() {
                    state.restore(undo.record, undo.index);
                }
                self.reset_library_covers();
                true
            }
            Screen::Favorites => {
                let Some(undo) = self
                    .favorites_state
                    .as_mut()
                    .and_then(|state| state.undo.take())
                else {
                    return false;
                };
                self.history_db.set_favorite(&undo.record);
                if let Some(state) = self.favorites_state.as_mut() {
                    state.restore(undo.record, undo.index);
                }
                self.reset_library_covers();
                self.sync_card_favorites();
                true
            }
            _ => false,
        }
    }

    /// 历史/收藏工具栏：切换倒序/正序。
    pub(crate) fn toggle_library_sort(&mut self) -> bool {
        let toggled = match self.screen {
            Screen::History => self
                .history_state
                .as_mut()
                .is_some_and(HistoryState::toggle_sort),
            Screen::Favorites => self
                .favorites_state
                .as_mut()
                .is_some_and(FavoritesState::toggle_sort),
            _ => false,
        };
        if toggled {
            self.persist_library_filter();
        }
        toggled
    }
    /// 历史/收藏工具栏：切换按天/按月分组。
    pub(crate) fn toggle_library_group(&mut self) -> bool {
        let toggled = match self.screen {
            Screen::History => self
                .history_state
                .as_mut()
                .is_some_and(HistoryState::toggle_group),
            Screen::Favorites => self
                .favorites_state
                .as_mut()
                .is_some_and(FavoritesState::toggle_group),
            _ => false,
        };
        if toggled {
            self.persist_library_filter();
        }
        toggled
    }

    /// 把当前历史/收藏的分组与排序偏好写回应用配置（settings.json）。
    fn persist_library_filter(&mut self) {
        let prefs = match self.screen {
            Screen::History => self
                .history_state
                .as_ref()
                .map(|state| (state.filter.group_month(), state.filter.sort_desc)),
            Screen::Favorites => self
                .favorites_state
                .as_ref()
                .map(|state| (state.filter.group_month(), state.filter.sort_desc)),
            _ => None,
        };
        let Some((month, sort_desc)) = prefs else {
            return;
        };
        let mut settings = self.settings.settings();
        if settings.library_group_month == month && settings.library_sort_desc == sort_desc {
            return;
        }
        settings.library_group_month = month;
        settings.library_sort_desc = sort_desc;
        self.settings.replace_settings(settings.clone());
        save_settings(settings);
    }
    /// 历史/收藏工具栏：清除搜索关键词并把光标移回第一项。
    pub(crate) fn clear_library_query(&mut self) -> bool {
        match self.screen {
            Screen::History => self
                .history_state
                .as_mut()
                .is_some_and(HistoryState::clear_query),
            Screen::Favorites => self
                .favorites_state
                .as_mut()
                .is_some_and(FavoritesState::clear_query),
            _ => false,
        }
    }
    /// 删除/撤销后封面下标已移位：清掉在途任务，只补缺图槽位。
    pub(crate) fn reset_library_covers(&mut self) {
        self.reset_covers();
        let headers = std::collections::BTreeMap::new();
        match self.screen {
            Screen::History => {
                let pending: Vec<(usize, String)> = self
                    .history_state
                    .as_ref()
                    .map(|state| {
                        state
                            .records
                            .iter()
                            .enumerate()
                            .filter(|(index, _)| {
                                state.covers.get(*index).is_none_or(|slot| slot.is_none())
                            })
                            .map(|(index, record)| {
                                (index, record.vod_pic.clone().unwrap_or_default())
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                for (index, pic) in pending {
                    self.enqueue_cover(CoverSlot::History(index), &pic, &headers);
                }
            }
            Screen::Favorites => {
                let pending: Vec<(usize, String)> = self
                    .favorites_state
                    .as_ref()
                    .map(|state| {
                        state
                            .records
                            .iter()
                            .enumerate()
                            .filter(|(index, _)| {
                                state.covers.get(*index).is_none_or(|slot| slot.is_none())
                            })
                            .map(|(index, record)| {
                                (index, record.vod_pic.clone().unwrap_or_default())
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                for (index, pic) in pending {
                    self.enqueue_cover(CoverSlot::Favorite(index), &pic, &headers);
                }
            }
            _ => {}
        }
    }
    pub(crate) fn open_sources(&mut self) -> bool {
        self.cancel_request();
        self.error = None;
        if self.source_directory.is_empty() && !self.home.sites().is_empty() {
            self.source_directory = self.home.sites().to_vec();
            self.home.set_total_sites(self.source_directory.len());
        }
        self.push_screen(Screen::Sources);
        true
    }
    /// 「管理内容源」里的「打开」：首页的范围换成那个片源。
    pub(crate) fn open_directory_source(&mut self, index: usize) -> bool {
        let Some(site) = self.source_directory.get(index).cloned() else {
            return false;
        };
        if self.settings.settings().disabled_sites.contains(&site.key) {
            return false;
        }
        self.home_menu = None;
        // 首页是顶层目的地：从内容源打开站点后返回键不再退回内容源页。
        self.jump_screen(Screen::Home);
        self.set_home_scope(Some(site));
        true
    }
    /// 换首页的范围：`None` 聚合所有启用的片源，`Some` 只看那个片源；范围没变返回 `false`。
    /// 货架、分类标签与筛选都随范围作废重拉，否则选完片源看到的仍是旧范围的内容。
    pub(crate) fn set_home_scope(&mut self, site: Option<Site>) -> bool {
        if self.home_site.as_ref().map(|site| &site.key) == site.as_ref().map(|site| &site.key) {
            return false;
        }
        self.home_sheet = None;
        self.cancel_request();
        self.error = None;
        self.current_site = site.clone();
        self.home_site = site;
        self.start_home_feed();
        self.sync_home_filters();
        true
    }
    /// 打开范围抽屉；光标还没落下，按方向键时从当前范围起算。
    pub(crate) fn open_home_scope(&mut self) -> bool {
        self.home_sheet = Some(HomeSheet::Scope { cursor: None });
        true
    }
    /// 当前范围在范围抽屉里的行号：`0` 是「全部」，之后按片源顺序。
    pub(crate) fn scope_row(&self) -> usize {
        self.home_site
            .as_ref()
            .and_then(|current| {
                self.home
                    .sites()
                    .iter()
                    .position(|site| site.key == current.key)
            })
            .map_or(0, |position| position + 1)
    }
    /// 范围抽屉里上下移动；没移动过时从当前范围起算；到头返回 `false`。
    pub(crate) fn move_home_scope(&mut self, forward: bool) -> bool {
        if !matches!(self.home_sheet, Some(HomeSheet::Scope { .. })) {
            return false;
        }
        let current = self.scope_row();
        let Some(HomeSheet::Scope { cursor }) = self.home_sheet.as_mut() else {
            return false;
        };
        let from = cursor.unwrap_or(current);
        let next = match (forward, from.checked_sub(1)) {
            (true, _) => Some(from + 1),
            (false, Some(previous)) => Some(previous),
            (false, None) => None,
        };
        let Some(next) = next.filter(|next| *next <= self.home.sites().len()) else {
            return false;
        };
        if *cursor == Some(next) {
            return false;
        }
        *cursor = Some(next);
        true
    }
    /// 范围抽屉里选第 `index` 行：`0` 是「全部」，之后按片源顺序。
    pub(crate) fn select_home_scope(&mut self, index: usize) -> bool {
        if index == 0 {
            return self.set_home_scope(None);
        }
        let Some(site) = self.home.sites().get(index - 1).cloned() else {
            return false;
        };
        self.set_home_scope(Some(site))
    }
    /// 当前分类标签里属于首页范围片源的那个来源分类；范围是「全部」或停在推荐时为 `None`。
    /// 筛选只对单个片源有意义：聚合分类里各站的筛选条件互不相同，没法一起选。
    pub(crate) fn scoped_category(&self) -> Option<&Category> {
        let site = self.home_site.as_ref()?;
        let index = self.home.active_tab().checked_sub(1)?;
        let entry = self.home_categories.get(index)?;
        entry
            .sources
            .iter()
            .find(|source| source.site.key == site.key)
            .map(|source| &source.category)
    }
    /// 当前分类里能用的筛选条件数（顺序即筛选抽屉里的行序）。
    fn scoped_filter_count(&self) -> usize {
        self.scoped_category().map_or(0, |category| {
            category
                .filters
                .iter()
                .filter(|filter| filter.is_usable())
                .count()
        })
    }
    /// 让标签条知道当前分类有没有「筛选」、生效了几条；没有筛选条件时筛选抽屉自己收起。
    pub(crate) fn sync_home_filters(&mut self) {
        let available = self.scoped_filter_count();
        if available == 0 && matches!(self.home_sheet, Some(HomeSheet::Filters { .. })) {
            self.home_sheet = None;
        }
        let active = self
            .home_filters
            .iter()
            .filter(|choice| choice.is_some())
            .count();
        self.home.set_filters(available, active);
    }
    /// 打开筛选抽屉：草稿从生效中的选择开始（没选过的条件都是「全部」）。
    pub(crate) fn open_home_filters(&mut self) -> bool {
        let count = self.scoped_filter_count();
        if count == 0 {
            return false;
        }
        let choices = (0..count)
            .map(|index| self.home_filters.get(index).copied().flatten())
            .collect();
        self.home_sheet = Some(HomeSheet::Filters { choices, row: 0 });
        true
    }
    /// 筛选抽屉：第 `row` 个条件选第 `value` 个值，`None` 是「全部」。
    pub(crate) fn set_home_filter_choice(&mut self, row: usize, value: Option<usize>) -> bool {
        let Some(HomeSheet::Filters { choices, .. }) = self.home_sheet.as_mut() else {
            return false;
        };
        let Some(slot) = choices.get_mut(row) else {
            return false;
        };
        if *slot == value {
            return false;
        }
        *slot = value;
        true
    }
    /// 筛选抽屉的「重置」：所有条件回到「全部」。
    pub(crate) fn reset_home_filter_choices(&mut self) -> bool {
        let Some(HomeSheet::Filters { choices, .. }) = self.home_sheet.as_mut() else {
            return false;
        };
        let changed = choices.iter().any(|choice| choice.is_some());
        choices.fill(None);
        changed
    }
    /// 筛选抽屉的「确定」：按草稿重新取当前分类；之后标签条末尾显示生效的条件数。
    pub(crate) fn apply_home_filters(&mut self) -> bool {
        let Some(HomeSheet::Filters { choices, .. }) = self.home_sheet.take() else {
            return false;
        };
        self.home_filters = choices;
        self.reload_active_category()
    }
    /// 按当前分类与生效中的筛选重建聚合并重新取第一页（筛选「确定」、遥控刷新共用）。
    pub(crate) fn reload_active_category(&mut self) -> bool {
        let Some(category) = self.scoped_category().cloned() else {
            return false;
        };
        let Some(site) = self.home_site.clone() else {
            return false;
        };
        let source = catalog::CategorySource {
            site,
            type_id: category.type_id.clone(),
            extend: catalog::category_extend_with(&category, &self.home_filters),
        };
        self.cancel_request();
        self.error = None;
        self.list = None;
        self.reset_covers();
        self.list_page = 1;
        self.list_pages = 0;
        self.list_append = false;
        self.category_feed = Some(catalog::CategoryFeed::new(vec![source]));
        self.sync_home_filters();
        self.request_category_feed(false)
    }
    /// 筛选抽屉里上下换条件；到头返回 `false`。
    pub(crate) fn move_home_filter_row(&mut self, forward: bool) -> bool {
        let Some(HomeSheet::Filters { choices, row }) = self.home_sheet.as_mut() else {
            return false;
        };
        let last = choices.len().saturating_sub(1);
        let next = if forward {
            (*row + 1).min(last)
        } else {
            row.saturating_sub(1)
        };
        if next == *row {
            return false;
        }
        *row = next;
        true
    }
    /// 筛选抽屉里左右换当前条件的值：「全部」→ 第一个值 → … → 最后一个值。
    pub(crate) fn move_home_filter_value(&mut self, forward: bool) -> bool {
        let Some(row) = self.home_sheet.as_ref().and_then(|sheet| match sheet {
            HomeSheet::Filters { row, .. } => Some(*row),
            HomeSheet::Scope { .. } => None,
        }) else {
            return false;
        };
        let count = self
            .scoped_category()
            .and_then(|category| {
                category
                    .filters
                    .iter()
                    .filter(|filter| filter.is_usable())
                    .nth(row)
            })
            .map_or(0, |filter| filter.sent_values().count());
        let Some(HomeSheet::Filters { choices, .. }) = self.home_sheet.as_mut() else {
            return false;
        };
        let Some(slot) = choices.get_mut(row) else {
            return false;
        };
        let current = slot.unwrap_or(0);
        let next = if forward {
            if current + 1 >= count {
                None
            } else {
                Some(current + 1)
            }
        } else if current == 0 {
            Some(count.saturating_sub(1))
        } else {
            Some(current - 1)
        };
        if *slot == next {
            return false;
        }
        *slot = next;
        true
    }
    /// 关掉首页的浮层；筛选抽屉关闭时不应用改动。
    pub(crate) fn close_home_sheet(&mut self) -> bool {
        self.home_sheet.take().is_some()
    }
    pub(crate) fn toggle_source(&mut self, index: usize) -> bool {
        let Some(site) = self.source_directory.get(index).cloned() else {
            return false;
        };
        let mut settings = self.settings.settings().clone();
        if let Some(position) = settings
            .disabled_sites
            .iter()
            .position(|key| key == &site.key)
        {
            settings.disabled_sites.remove(position);
        } else {
            settings.disabled_sites.push(site.key.clone());
        }
        self.settings.replace_settings(settings.clone());
        save_settings(settings);
        self.apply_source_filter();
        true
    }
    /// 按启用状态重建首页片源集合；集合真的变了，首页那次聚合的货架与分类标签就作废重拉。
    ///
    /// 停用的片源不该继续出现在首页，所以失效发生在唯一的 setter 里，调用点不需要自己记得。
    pub(crate) fn apply_source_filter(&mut self) {
        let disabled = self.settings.settings().disabled_sites.clone();
        let active: Vec<Site> = self
            .source_directory
            .iter()
            .filter(|site| !disabled.contains(&site.key))
            .cloned()
            .collect();
        let changed = active.len() != self.home.sites().len()
            || active
                .iter()
                .zip(self.home.sites())
                .any(|(left, right)| left.key != right.key);
        self.home.set_sites(active);
        self.home.set_total_sites(self.source_directory.len());
        if self
            .home_site
            .as_ref()
            .is_some_and(|site| !self.home.sites().iter().any(|s| s.key == site.key))
        {
            self.home_site = None;
        }
        if changed {
            self.start_home_feed();
        }
    }
    pub(crate) fn open_settings(&mut self) -> bool {
        self.cancel_request();
        self.push_screen(Screen::Settings);
        self.text_edit = None;
        self.error = None;
        self.settings.back_page();
        true
    }
    /// 主导航（侧栏/底部导航）切换页面。
    pub(crate) fn navigate_nav(&mut self, target: pholix_ui::NavTarget) -> bool {
        self.cancel_request();
        self.error = None;
        match target {
            pholix_ui::NavTarget::Home => {
                self.jump_screen(Screen::Home);
                self.home_menu = None;
                self.refresh_home_history();
                self.resume_home_tab();
                true
            }
            pholix_ui::NavTarget::Live => self.open_live(),
            pholix_ui::NavTarget::Me => self.open_me(),
            pholix_ui::NavTarget::Favorites => {
                self.jump_screen(Screen::Favorites);
                self.open_favorites()
            }
            pholix_ui::NavTarget::History => {
                self.jump_screen(Screen::History);
                self.open_history()
            }
        }
    }
    /// 打开「我的」顶层页。
    pub(crate) fn open_me(&mut self) -> bool {
        self.cancel_request();
        self.error = None;
        self.home_menu = None;
        self.jump_screen(Screen::Me);
        self.sync_me_summary();
        true
    }
    /// 刷新「我的」页入口摘要：近 60 天历史数、收藏总数与启用内容源数。
    pub(crate) fn sync_me_summary(&mut self) {
        let history = self.history_db.recent_count().unwrap_or(0);
        let favorites = self.history_db.keeps_count(0).unwrap_or(0)
            + self.history_db.keeps_count(1).unwrap_or(0);
        let sources = self.home.sites().len();
        self.me.set_summary(pholix_feature_me::MeSummary {
            history,
            favorites,
            sources,
        });
    }
    /// 激活「我的」页当前入口。
    pub(crate) fn activate_me(&mut self) -> bool {
        let Some(entry) = self.me.selected() else {
            return false;
        };
        match entry {
            MeEntry::History => self.open_history(),
            MeEntry::Favorites => self.open_favorites(),
            MeEntry::Sources => self.open_sources(),
            MeEntry::Settings => self.open_settings(),
        }
    }
    /// 首页空态/错误页的「填写配置地址」：打开设置里的配置地址输入页。
    pub(crate) fn open_config_url(&mut self) -> bool {
        self.cancel_request();
        let url = self.settings.settings().config_url;
        self.text_edit = Some(TextSettingState::config_url(&url));
        self.push_screen(Screen::Settings);
        self.error = None;
        true
    }
    /// 当前页面的「保存」按钮：提交文本设置/密钥页/翻译服务编辑页。
    pub(crate) fn save_active_edit(&mut self) -> bool {
        if let Some(edit) = self.text_edit.as_mut() {
            edit.mark_saved();
            return true;
        }
        if self.screen == Screen::Keys {
            if let Some(keys) = self.keys.as_mut() {
                keys.mark_saved();
                return true;
            }
            return false;
        }
        if self.screen == Screen::TranslationServiceEdit {
            if let Some(edit) = self.translation_edit.as_mut() {
                edit.mark_saved();
                return true;
            }
            return false;
        }
        false
    }
    /// 配置地址页按 Enter 保存：写偏好并立即重载配置。
    /// 汇总 type 3 站点与磁盘缓存，打开插件管理页。
    pub(crate) fn open_plugins(&mut self) {
        self.text_edit = None;
        let entries: Vec<PluginEntry> = self
            .home
            .sites()
            .iter()
            .filter(|site| site.kind == Some(3))
            .map(|site| {
                let cache = catalog::plugin_cache(&site.api);
                PluginEntry {
                    name: if site.name.is_empty() {
                        site.key.clone()
                    } else {
                        site.name.clone()
                    },
                    key: site.key.clone(),
                    api: site.api.clone(),
                    cached: cache.cached,
                    fresh: cache.fresh,
                    size: cache.size,
                }
            })
            .collect();
        self.plugins = Some(PluginsState::new(entries, catalog::plugin_crashes(4)));
    }
    /// 清理选中插件的源码缓存；下次进入站点会重新下载。
    pub(crate) fn clear_selected_plugin(&mut self) -> bool {
        let Some(api) = self
            .plugins
            .as_ref()
            .and_then(PluginsState::selected)
            .map(|entry| entry.api.clone())
        else {
            return false;
        };
        let removed = catalog::clear_plugin(&api);
        if let Some(plugins) = self.plugins.as_mut() {
            plugins.mark_cleared();
            if !removed {
                plugins.set_note(pholix_ui::t!("plugins.no_cache"));
            }
        }
        true
    }
    pub(crate) fn poll_text_edit(&mut self) -> bool {
        let Some(edit) = self.text_edit.as_ref() else {
            return false;
        };
        if !edit.saved() {
            return false;
        }
        let kind = edit.kind();
        let value = edit.value();
        self.text_edit = None;
        match kind {
            TextSettingKind::ConfigUrl => {
                self.settings.set_config_url(value);
                save_settings(self.settings.settings());
                self.reload_config()
            }
            TextSettingKind::UserAgent => {
                self.settings.set_user_agent(value.clone());
                save_settings(self.settings.settings());
                apply_user_agent(&value);
                self.settings.set_note(if value.is_empty() {
                    pholix_ui::t!("settings.ua_reset")
                } else {
                    pholix_ui::t!("settings.ua_saved")
                });
                true
            }
            TextSettingKind::DanmakuApiUrl => {
                self.settings.set_danmaku_api_url(value.clone());
                save_settings(self.settings.settings());
                if self.screen == Screen::DanmakuSearch {
                    let (keyword, episode) = self.danmaku_search_page.as_ref().map_or_else(
                        || (String::new(), String::new()),
                        |page| (page.keyword(), page.episode()),
                    );
                    if !self.effective_danmaku_api().is_empty() && !keyword.is_empty() {
                        self.start_manual_danmaku_search(&keyword, &episode);
                    } else if let Some(page) = self.danmaku_search_page.as_mut() {
                        page.set_note(if value.is_empty() {
                            pholix_ui::t!("settings.danmaku_api_reset")
                        } else {
                            pholix_ui::t!("settings.danmaku_api_saved")
                        });
                    }
                    return true;
                }
                self.settings.set_note(if value.is_empty() {
                    pholix_ui::t!("settings.danmaku_api_reset")
                } else {
                    pholix_ui::t!("settings.danmaku_api_saved")
                });
                true
            }
        }
    }
    /// 执行设置页动作；返回状态是否变化。
    /// 切换当前字幕站开关并立即落盘。
    pub(crate) fn toggle_subtitle_service(&mut self) -> bool {
        let Some(page) = self.subtitle_services.as_mut() else {
            return false;
        };
        if !page.toggle_selected() {
            return false;
        }
        let settings = page.settings();
        self.settings.replace_settings(settings.clone());
        save_settings(settings);
        true
    }
    /// 把翻译服务列表页的开关变化写回设置并落盘。
    pub(crate) fn sync_translation_services_settings(&mut self) -> bool {
        let Some(page) = self.translation_services.as_ref() else {
            return false;
        };
        let settings = page.settings();
        self.settings.replace_settings(settings.clone());
        save_settings(settings);
        true
    }
    /// 把当前选中的翻译服务上移/下移一位并保存优先级。
    pub(crate) fn move_translation_service(&mut self, delta: isize) -> bool {
        let Some(page) = self.translation_services.as_mut() else {
            return false;
        };
        if !page.move_selected(delta) {
            return false;
        }
        self.sync_translation_services_settings()
    }
    /// Enter：切换免配置服务，或打开需配置服务的编辑页。
    pub(crate) fn activate_translation_service(&mut self) -> bool {
        let Some(page) = self.translation_services.as_mut() else {
            return false;
        };
        if !page.activate() {
            return false;
        }
        let Some(action) = page.take_action() else {
            return false;
        };
        match action {
            TranslationServicesAction::Changed => self.sync_translation_services_settings(),
            TranslationServicesAction::Edit(service) => {
                self.open_translation_edit(service);
                true
            }
            TranslationServicesAction::ChatGpt => {
                self.open_chatgpt_account();
                true
            }
        }
    }
    /// 打开翻译服务编辑页；有模型的服务先展示缓存列表，过期时后台刷新。
    pub(crate) fn open_translation_edit(&mut self, service: pholix_subtitle::translate::Service) {
        let setting = self.settings.settings().translation_setting(service);
        self.translation_edit = Some(TranslationServiceEditState::new(service, &setting));
        if service.has_model() {
            let config = self
                .settings
                .settings()
                .translation_config(service)
                .with_resolved_model();
            self.start_translation_models(config);
        }
        self.screen = Screen::TranslationServiceEdit;
    }
    /// 打开 ChatGPT 账号页。
    pub(crate) fn open_chatgpt_account(&mut self) {
        let mut page = ChatGptAccountState::new();
        page.set_account(
            chatgpt_active_label(&self.chatgpt_account),
            chatgpt_profile_pairs(&self.chatgpt_account),
        );
        self.chatgpt_page = Some(page);
        self.screen = Screen::ChatGptAccount;
    }
    /// 把账号状态同步到账号页与翻译服务列表页。
    pub(crate) fn sync_chatgpt_views(&mut self) {
        let active = chatgpt_active_label(&self.chatgpt_account);
        let profiles = chatgpt_profile_pairs(&self.chatgpt_account);
        if let Some(page) = self.chatgpt_page.as_mut() {
            page.set_account(active.clone(), profiles);
        }
        if let Some(page) = self.translation_services.as_mut() {
            page.set_chatgpt_account(active);
        }
    }
    /// Enter：账号页按状态触发登录/取消/退出。
    pub(crate) fn activate_chatgpt_account(&mut self) -> bool {
        let Some(page) = self.chatgpt_page.as_mut() else {
            return false;
        };
        let triggered = if page.signing_in() {
            page.cancel()
        } else if page.active().is_some() {
            page.sign_out()
        } else {
            page.sign_in_new()
        };
        triggered && self.handle_chatgpt_action()
    }
    /// 消费账号页动作：登录、取消、退出或打开用量页面。
    pub(crate) fn handle_chatgpt_action(&mut self) -> bool {
        let Some(action) = self
            .chatgpt_page
            .as_mut()
            .and_then(ChatGptAccountState::take_action)
        else {
            return false;
        };
        match action {
            ChatGptAccountAction::SignIn(client_id) => self.start_chatgpt_sign_in(client_id),
            ChatGptAccountAction::Cancel => self.cancel_chatgpt_sign_in(),
            ChatGptAccountAction::SignOut => self.start_chatgpt_sign_out(),
            ChatGptAccountAction::Usage => {
                self.pending_external_url =
                    Some(pholix_subtitle::translate::chatgpt::USAGE_URL.to_owned());
                true
            }
        }
    }
    /// 开始 ChatGPT 登录：原生端起本地回调监听并在浏览器打开授权页。
    pub(crate) fn start_chatgpt_sign_in(&mut self, client_id: Option<String>) -> bool {
        if self.chatgpt_page.is_none()
            || self
                .chatgpt_page
                .as_ref()
                .is_some_and(|page| page.signing_in() || page.signing_out())
        {
            return false;
        }
        let consent = match self.chatgpt_account.begin(client_id.as_deref()) {
            Ok(consent) => consent,
            Err(error) => {
                if let Some(page) = self.chatgpt_page.as_mut() {
                    page.set_note(error.to_string());
                }
                return true;
            }
        };
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (client_id, consent);
            if let Some(page) = self.chatgpt_page.as_mut() {
                page.set_note(pholix_ui::t!("chatgpt.sign_in_unsupported").to_owned());
            }
            true
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if cfg!(test) {
                if let Some(page) = self.chatgpt_page.as_mut() {
                    page.set_note(pholix_ui::t!("chatgpt.test_skip").to_owned());
                }
                return true;
            }
            if let Some(page) = self.chatgpt_page.as_mut() {
                page.set_signing_in(true);
                page.set_note(pholix_ui::t!("chatgpt.browser_opened").to_owned());
            }
            let (tx, rx) = mpsc::channel();
            self.chatgpt_rx = Some(rx);
            self.chatgpt_cancel = Some(spawn_chatgpt_sign_in(
                self.chatgpt_account.clone(),
                client_id,
                consent,
                tx,
            ));
            true
        }
    }
    /// 取消正在进行的登录。
    pub(crate) fn cancel_chatgpt_sign_in(&mut self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(cancel) = self.chatgpt_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.chatgpt_rx = None;
        if let Some(page) = self.chatgpt_page.as_mut() {
            page.set_signing_in(false);
            page.set_note(pholix_ui::t!("chatgpt.cancelled").to_owned());
        }
        true
    }
    /// 退出当前账号：本地立即清除令牌，原生端后台吊销刷新令牌。
    pub(crate) fn start_chatgpt_sign_out(&mut self) -> bool {
        let Some((client_id, _)) = self.chatgpt_account.active() else {
            return false;
        };
        let client_id = client_id.to_owned();
        let refresh = match self.chatgpt_account.sign_out(&client_id) {
            Ok(refresh) => refresh,
            Err(error) => {
                if let Some(page) = self.chatgpt_page.as_mut() {
                    page.set_note(error.to_string());
                }
                return true;
            }
        };
        save_chatgpt_account(&self.chatgpt_account);
        self.sync_chatgpt_views();
        if self
            .chatgpt_page
            .as_ref()
            .is_some_and(|page| page.signing_in() || page.signing_out())
        {
            return true;
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (client_id, refresh);
            if let Some(page) = self.chatgpt_page.as_mut() {
                page.set_note(pholix_ui::t!("chatgpt.signed_out").to_owned());
            }
            true
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if cfg!(test) {
                if let Some(page) = self.chatgpt_page.as_mut() {
                    page.set_note(pholix_ui::t!("chatgpt.signed_out").to_owned());
                }
                return true;
            }
            if let Some(page) = self.chatgpt_page.as_mut() {
                page.set_signing_out(true);
                page.set_note(pholix_ui::t!("chatgpt.signing_out").to_owned());
            }
            let (tx, rx) = mpsc::channel();
            self.chatgpt_rx = Some(rx);
            std::thread::spawn(move || {
                let revoked = revoke_chatgpt_token(&client_id, &refresh);
                let _ = tx.send(ChatGptEvent::Revoked(revoked));
            });
            true
        }
    }
    /// 取模型目录快照：先查内存缓存（按指纹），再查原生磁盘（按服务最近一次成功结果）。
    pub(crate) fn model_snapshot(
        &self,
        service: pholix_subtitle::translate::Service,
        source: &str,
    ) -> ModelSnapshot {
        if let Some((_, snapshot)) = self
            .translation_models_cache
            .iter()
            .find(|(key, _)| key == source)
        {
            return snapshot.clone();
        }
        load_model_snapshot(service, source).unwrap_or_default()
    }
    /// 记入模型目录内存缓存，超出容量时丢弃最旧的条目。
    pub(crate) fn remember_model_snapshot(&mut self, source: String, snapshot: ModelSnapshot) {
        self.translation_models_cache
            .retain(|(key, _)| key != &source);
        self.translation_models_cache.push((source, snapshot));
        if self.translation_models_cache.len() > MODEL_CATALOG_CAPACITY {
            let excess = self.translation_models_cache.len() - MODEL_CATALOG_CAPACITY;
            self.translation_models_cache.drain(..excess);
        }
    }
    /// 先展示缓存的模型列表；缓存过期（成功 24h / 失败 15min）时后台拉取，
    /// 同一指纹已在拉取时直接复用。
    pub(crate) fn start_translation_models(&mut self, config: pholix_subtitle::translate::Config) {
        use pholix_subtitle::translate::models;

        let Some(url) = models::models_url(&config) else {
            return;
        };
        let source = models::fingerprint(&config, &url);
        let snapshot = self.model_snapshot(config.service, &source);
        if let Some(edit) = self.translation_edit.as_mut() {
            edit.set_models(snapshot.models.clone());
        }
        if models::is_fresh(snapshot.checked_ms, snapshot.failed, now_millis()) {
            return;
        }
        if self.translation_models_rx.is_some()
            && self.translation_models_source.as_ref() == Some(&(config.service, source.clone()))
        {
            if let Some(edit) = self.translation_edit.as_mut() {
                edit.set_models_loading(true);
            }
            return;
        }
        if cfg!(test) {
            return;
        }
        if let Some(edit) = self.translation_edit.as_mut() {
            edit.set_models_loading(true);
        }
        self.translation_models_rx = None;
        let (tx, rx) = mpsc::channel();
        self.translation_models_source = Some((config.service, source));
        #[cfg(not(target_arch = "wasm32"))]
        {
            let waker = self.wake.0.clone();
            std::thread::spawn(move || {
                let result = fetch_translation_models(&config);
                let _ = tx.send(result);
                if let Some(waker) = waker {
                    waker();
                }
            });
        }
        #[cfg(target_arch = "wasm32")]
        {
            let result = fetch_translation_models(&config);
            let _ = tx.send(result);
        }
        self.translation_models_rx = Some(rx);
    }
    /// 对全部可用翻译服务并发测速，完成后按耗时重排优先级。
    pub(crate) fn start_translation_sort(&mut self) -> bool {
        let Some(page) = self.translation_services.as_ref() else {
            return false;
        };
        if page.sorting() {
            return false;
        }
        let settings = self.settings.settings();
        let ready: Vec<_> = settings
            .translation_service_order()
            .into_iter()
            .filter(|service| settings.translation_service_ready(*service))
            .map(|service| {
                (
                    service,
                    settings.translation_config(service).with_resolved_model(),
                )
            })
            .collect();
        if ready.is_empty() {
            if let Some(page) = self.translation_services.as_mut() {
                page.set_note(pholix_ui::t!("translate.no_probe_services"));
            }
            return true;
        }
        #[cfg(target_arch = "wasm32")]
        {
            if cfg!(test) {
                return true;
            }
            if let Some(page) = self.translation_services.as_mut() {
                page.set_note(String::new());
            }
            let language = subtitle_translate_language(&self.settings.settings());
            let sample = translation_probe_sample(&language).to_owned();
            let mut timings = Vec::with_capacity(ready.len());
            for (service, config) in ready {
                let start = wasm_now_ms();
                let ok = probe_translation(&config, &sample, &language).is_ok();
                let elapsed = (wasm_now_ms() - start).max(0.0);
                let elapsed = if elapsed.is_finite() {
                    elapsed.ceil() as u64
                } else {
                    0
                };
                timings.push((service, if ok { elapsed.max(1) } else { 0 }));
            }
            self.finish_translation_sort_with(timings);
            true
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(page) = self.translation_services.as_mut() else {
                return false;
            };
            page.set_sorting(true);
            page.set_note(String::new());
            if cfg!(test) {
                return true;
            }
            let language = subtitle_translate_language(&self.settings.settings());
            let sample = translation_probe_sample(&language).to_owned();
            let pending = ready.len();
            let (tx, rx) = mpsc::channel();
            let waker = self.wake.0.clone();
            for (service, config) in ready {
                let tx = tx.clone();
                let waker = waker.clone();
                let sample = sample.clone();
                let language = language.clone();
                std::thread::spawn(move || {
                    let start = std::time::Instant::now();
                    let ok = probe_translation(&config, &sample, &language).is_ok();
                    let elapsed = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
                    let _ = tx.send((service, if ok { elapsed.max(1) } else { 0 }));
                    if let Some(waker) = waker {
                        waker();
                    }
                });
            }
            self.translation_sort_pending = pending;
            self.translation_sort_timings.clear();
            self.translation_sort_rx = Some(rx);
            true
        }
    }
    /// 收集测速结果；全部返回后按耗时重排并写回设置。
    pub(crate) fn poll_translation_sort(&mut self) -> bool {
        let mut dirty = false;
        if let Some(rx) = self.translation_sort_rx.as_ref() {
            loop {
                match rx.try_recv() {
                    Ok((service, elapsed)) => {
                        self.translation_sort_timings.push((service, elapsed));
                        self.translation_sort_pending =
                            self.translation_sort_pending.saturating_sub(1);
                        dirty = true;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.translation_sort_pending = 0;
                        dirty = true;
                        break;
                    }
                }
            }
            if self.translation_sort_pending == 0 {
                self.translation_sort_rx = None;
                self.finish_translation_sort();
                dirty = true;
            }
        }
        dirty
    }
    pub(crate) fn finish_translation_sort(&mut self) {
        let timings = std::mem::take(&mut self.translation_sort_timings);
        self.finish_translation_sort_with(timings);
    }
    pub(crate) fn finish_translation_sort_with(
        &mut self,
        timings: Vec<(pholix_subtitle::translate::Service, u64)>,
    ) {
        let mut settings = self.settings.settings();
        let applied = settings.apply_translation_probe_order(&timings);
        self.settings.replace_settings(settings.clone());
        if applied {
            save_settings(settings.clone());
        }
        if let Some(page) = self.translation_services.as_mut() {
            page.replace_settings(settings);
            page.set_sorting(false);
            page.set_note(if applied {
                pholix_ui::t!("translate.sorted_by_probe")
            } else {
                pholix_ui::t!("translate.sort_failed")
            });
        }
    }
    /// 测试当前编辑页的翻译配置；配置不完整时编辑页直接显示原因。
    pub(crate) fn test_translation_service(&mut self) -> bool {
        let Some(edit) = self.translation_edit.as_mut() else {
            return false;
        };
        let Some(config) = edit.start_test() else {
            return true;
        };
        let language = subtitle_translate_language(&self.settings.settings());
        let sample = translation_probe_sample(&language).to_owned();
        #[cfg(not(target_arch = "wasm32"))]
        {
            if cfg!(test) {
                return true;
            }
            let (tx, rx) = mpsc::channel();
            let waker = self.wake.0.clone();
            std::thread::spawn(move || {
                let result = probe_translation(&config, &sample, &language);
                let _ = tx.send(result);
                if let Some(waker) = waker {
                    waker();
                }
            });
            self.translation_probe_rx = Some(rx);
        }
        #[cfg(target_arch = "wasm32")]
        {
            let result = probe_translation(&config, &sample, &language);
            let (tx, rx) = mpsc::channel();
            let _ = tx.send(result);
            self.translation_probe_rx = Some(rx);
        }
        true
    }
    /// 翻译测试结果到达后写回编辑页。
    pub(crate) fn poll_translation_probe(&mut self) -> bool {
        let Some(rx) = self.translation_probe_rx.as_ref() else {
            return false;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(pholix_ui::t!("translate.test_interrupted").to_owned())
            }
        };
        self.translation_probe_rx = None;
        if let Some(edit) = self.translation_edit.as_mut() {
            edit.finish_test(result);
            return true;
        }
        false
    }
    /// 模型列表到达后记入缓存并填入编辑页；编辑页已关闭时只缓存。
    pub(crate) fn poll_translation_models(&mut self) -> bool {
        let Some(rx) = self.translation_models_rx.as_ref() else {
            return false;
        };
        match rx.try_recv() {
            Ok(result) => {
                self.translation_models_rx = None;
                let Some((service, source)) = self.translation_models_source.take() else {
                    return false;
                };
                let checked_ms = now_millis();
                let previous = self.model_snapshot(service, &source);
                let (snapshot, models) = match result {
                    Ok(models) => {
                        save_model_snapshot(service, &source, &models, checked_ms);
                        (
                            ModelSnapshot {
                                models: models.clone(),
                                checked_ms,
                                failed: false,
                            },
                            Some(models),
                        )
                    }
                    Err(_) => (
                        ModelSnapshot {
                            models: previous.models.clone(),
                            checked_ms,
                            failed: true,
                        },
                        None,
                    ),
                };
                let changed = snapshot.models != previous.models;
                self.remember_model_snapshot(source, snapshot);
                let Some(edit) = self.translation_edit.as_mut() else {
                    return false;
                };
                if edit.service() != service {
                    return false;
                }
                if changed && let Some(models) = models {
                    edit.set_models(models);
                } else {
                    edit.set_models_loading(false);
                }
                true
            }
            Err(mpsc::TryRecvError::Empty) => false,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.translation_models_rx = None;
                self.translation_models_source = None;
                if let Some(edit) = self.translation_edit.as_mut() {
                    edit.set_models_loading(false);
                }
                true
            }
        }
    }
    /// 翻译服务编辑页保存后回到列表页并刷新状态。
    pub(crate) fn poll_translation_edit(&mut self) -> bool {
        let Some(edit) = self.translation_edit.as_ref() else {
            return false;
        };
        if !edit.saved() {
            return false;
        }
        let service = edit.service();
        let endpoint = edit.endpoint();
        let key = edit.key();
        let model = edit.model();
        self.translation_edit = None;
        self.translation_models_rx = None;
        self.translation_models_source = None;
        self.translation_probe_rx = None;
        let mut settings = self.settings.settings();
        settings.save_translation_setting(service, &endpoint, &key, &model);
        let ready = settings.translation_service_ready(service);
        self.settings.replace_settings(settings.clone());
        save_settings(settings.clone());
        if let Some(page) = self.translation_services.as_mut() {
            page.replace_settings(settings);
        }
        self.settings.set_note(pholix_ui::tf!(
            "settings.translation_saved",
            (
                "service",
                &pholix_feature_settings::translation_service_label(service)
            ),
            (
                "status",
                &if ready {
                    pholix_ui::t!("settings.translation_service_available")
                } else {
                    pholix_ui::t!("settings.translation_service_incomplete")
                }
            )
        ));
        self.screen = Screen::TranslationServices;
        true
    }
    /// 收藏/取消收藏当前直播频道；返回状态是否变化。
    /// 进入或退出系统画中画；平台不支持时只提示，不改变播放状态。
    pub(crate) fn toggle_picture_in_picture(&mut self) -> bool {
        let Some(clip) = self.media.as_ref() else {
            return false;
        };
        // Android 由宿主 Activity 进入系统 PiP（Rune 的 Player PiP 在 Android 恒为不支持）。
        if pholix_platform::pip::supported() {
            let in_pip = self.player_in_pip || pholix_platform::pip::is_active();
            let (note, changed) = if in_pip {
                (
                    pholix_ui::t!("player.pip_exited"),
                    pholix_platform::pip::exit().is_ok(),
                )
            } else {
                let (width, height) = clip.natural_size().unwrap_or((16, 9));
                (
                    pholix_ui::t!("player.pip_entering"),
                    pholix_platform::pip::enter(width, height).is_ok(),
                )
            };
            self.subtitle_note = if changed {
                note.to_owned()
            } else {
                pholix_ui::t!("player.pip_unsupported").to_owned()
            };
            return true;
        }
        if clip.is_picture_in_picture() {
            clip.exit_picture_in_picture();
            self.subtitle_note = pholix_ui::t!("player.pip_exited").to_owned();
        } else if clip.can_enter_picture_in_picture() {
            clip.request_picture_in_picture();
            self.subtitle_note = pholix_ui::t!("player.pip_entering").to_owned();
        } else {
            self.subtitle_note = pholix_ui::t!("player.pip_unsupported").to_owned();
        }
        true
    }
    /// 首页「最近观看」横条的数据：按观看时间倒序，同一作品只留最近一次（最多 8 条）。
    fn home_history_records(&self) -> Vec<pholix_store::model::HistoryRecord> {
        pholix_playback::history::dedup_recent(self.history_db.recent().unwrap_or_default(), 8)
    }
    /// 刷新首页「最近观看」横条（最多 8 条），并排队封面。
    pub(crate) fn refresh_home_history(&mut self) {
        let records = self.home_history_records();
        let previews = records
            .iter()
            .map(|record| HistoryPreview {
                name: record
                    .vod_name
                    .clone()
                    .filter(|name| !name.trim().is_empty())
                    .unwrap_or_else(|| pholix_ui::t!("history.unknown").to_owned()),
                remark: super::library::history_subtitle(record),
                progress: super::library::history_progress(record),
            })
            .collect();
        self.home.set_history(previews);
        // 丢掉上一批首页历史封面任务，避免旧下标贴到新条目上。
        self.cover_queue
            .retain(|job| !matches!(job.slot, CoverSlot::HomeHistory(_)));
        self.cover_pending
            .retain(|(_, slot, _)| !matches!(slot, CoverSlot::HomeHistory(_)));
        let headers = std::collections::BTreeMap::new();
        let pics: Vec<String> = records
            .iter()
            .map(|record| record.vod_pic.clone().unwrap_or_default())
            .collect();
        for (index, pic) in pics.iter().enumerate() {
            self.enqueue_cover(CoverSlot::HomeHistory(index), pic, &headers);
        }
    }
    /// 同名记录只留最近一条；限长 `limit`。
    ///
    /// 「继续观看」按片子归并：不同片源/入口的同一部片子只出现一次。
    /// 读取最近 60 条历史并切到历史页。
    pub(crate) fn open_history(&mut self) -> bool {
        self.cancel_request();
        let records = pholix_playback::history::dedup_recent(
            self.history_db.recent().unwrap_or_default(),
            60,
        );
        let pics: Vec<String> = records
            .iter()
            .map(|record| record.vod_pic.clone().unwrap_or_default())
            .collect();
        let mut history = HistoryState::new(records, self.home.sites().to_vec());
        history.filter = super::library::LibraryFilter::from_settings(&self.settings.settings());
        self.history_state = Some(history);
        self.push_screen(Screen::History);
        self.reset_covers();
        let headers = std::collections::BTreeMap::new();
        for (index, pic) in pics.iter().enumerate() {
            self.enqueue_cover(CoverSlot::History(index), pic, &headers);
        }
        true
    }
    /// 从历史直接起播；type 4 站点重新取一次 playerContent。
    pub(crate) fn play_history(&mut self) -> bool {
        let Some(record) = self
            .history_state
            .as_ref()
            .and_then(HistoryState::selected)
            .cloned()
        else {
            return false;
        };
        self.play_history_record(record)
    }
    /// 首页最近观看横条第 `index` 条直接续播。
    pub(crate) fn play_home_history(&mut self, index: usize) -> bool {
        let Some(record) = self.home_history_records().into_iter().nth(index) else {
            return false;
        };
        self.play_history_record(record)
    }
    /// 起播一条历史记录；退出播放后回到进入播放前的那一页。
    fn play_history_record(&mut self, record: pholix_store::model::HistoryRecord) -> bool {
        let site = record.site_key.as_deref().and_then(|key| {
            self.home
                .sites()
                .iter()
                .find(|site| site.key == key)
                .cloned()
        });
        let Some(url) = record.episode_url.clone() else {
            return false;
        };
        if let Some(old) = self.media.take() {
            old.pause();
        }
        self.media_playback = None;
        self.current_site = site.clone();
        self.history_key = record.key.clone();
        self.episode_url = url.clone();
        self.player_title = record
            .vod_name
            .unwrap_or_else(|| pholix_ui::t!("player.title").to_owned());
        self.player_artist = record.vod_remarks.unwrap_or_default();
        self.player_episode_label.clear();
        self.player_artwork = record.vod_pic.unwrap_or_default();
        self.player_from_live = false;
        self.error = None;
        self.enter_player();
        if let Some(site) = site
            && needs_player_content(&site)
        {
            let flag = record.vod_flag.unwrap_or_default();
            self.cancel_request();
            let retry = RetryAction::Player {
                site: site.clone(),
                flag: flag.clone(),
                id: url.clone(),
            };
            return self.set_request(catalog::player(site, flag, url, None), retry);
        }
        let header = self
            .current_site
            .as_ref()
            .map_or_else(std::collections::BTreeMap::new, |site| site.header.clone());
        self.start_player(&url, &header, true);
        true
    }
    /// 搜索页保留上次关键词、搜索记录、热词与注音键盘设置。
    pub(crate) fn open_search(&mut self) -> bool {
        self.cancel_request();
        let settings = self.settings.settings();
        self.search.get_or_insert_with(SearchState::default);
        if let Some(search) = self.search.as_mut() {
            search.set_records(settings.search_records);
            search.set_zhuyin(settings.search_zhuyin);
            if search.keyword().is_empty() {
                search.set_words(settings.hot_words, false);
            }
        }
        self.search_word_query = None;
        self.push_screen(Screen::Search);
        self.sync_card_favorites();
        true
    }
    /// 按关键词直接进入搜索页并开始全局搜索（卡片长按）。
    pub(crate) fn search_keyword(&mut self, keyword: &str) -> bool {
        let keyword = keyword.trim();
        if keyword.is_empty() {
            return false;
        }
        self.cancel_request();
        let settings = self.settings.settings();
        self.search.get_or_insert_with(SearchState::default);
        if let Some(search) = self.search.as_mut() {
            search.set_records(settings.search_records);
            search.set_zhuyin(settings.search_zhuyin);
            search.set_words(settings.hot_words, false);
        }
        self.search_word_query = None;
        self.push_screen(Screen::Search);
        self.sync_card_favorites();
        self.handle_search_action(SearchAction::Start(keyword.to_owned()))
    }
    /// 执行搜索页交回的动作；返回状态是否变化。
    pub(crate) fn handle_search_action(&mut self, action: SearchAction) -> bool {
        match action {
            SearchAction::Start(keyword) => {
                if keyword.is_empty() {
                    return false;
                }
                let Some(search) = self.search.as_mut() else {
                    return false;
                };
                search.begin_search(&keyword);
                let mut settings = self.settings.settings();
                settings.record_search(&keyword);
                search.set_records(settings.search_records.clone());
                self.settings.replace_settings(settings.clone());
                save_settings(settings);
                let sites = self.home.sites().to_vec();
                let stream_keyword = keyword.clone();
                let stream = catalog::search_all_stream(sites, keyword, self.wake.0.clone());
                self.search_stream = None;
                if stream.is_none() {
                    if let Some(search) = self.search.as_mut() {
                        search.set_loading(false);
                    }
                    self.set_error(pholix_ui::t!("search.unavailable"));
                    return true;
                }
                self.search_stream = stream.map(|rx| (stream_keyword, rx));
                true
            }
            SearchAction::Zhuyin(enabled) => {
                let mut settings = self.settings.settings();
                settings.search_zhuyin = enabled;
                self.settings.replace_settings(settings.clone());
                save_settings(settings);
                true
            }
            SearchAction::Open(index) => {
                self.detail_autoplay = false;
                let Some(hit) = self
                    .search
                    .as_ref()
                    .and_then(|search| search.hits().get(index))
                    .cloned()
                else {
                    return false;
                };
                if hit.vod.vod_id.is_empty() {
                    return false;
                }
                self.current_site = Some(hit.site.clone());
                self.detail = None;
                self.detail_sources.clear();
                self.detail_sources_pending = None;
                self.reset_covers();
                self.push_screen(Screen::Detail);
                let retry = RetryAction::Detail {
                    site: hit.site.clone(),
                    id: hit.vod.vod_id.clone(),
                };
                self.set_request(
                    catalog::detail(hit.site, hit.vod.vod_id, self.wake.0.clone()),
                    retry,
                )
            }
        }
    }
    /// 卡片封面播放图标：打开详情并在详情落地后自动起播（失败则停在详情页）。
    pub(crate) fn open_card_play(&mut self, index: usize) -> bool {
        let opened = match self.screen {
            Screen::Home if self.home.active_tab() == 0 => self.open_home_poster(index),
            Screen::Home => self.open_vod_at(index),
            Screen::Search => self.handle_search_action(SearchAction::Open(index)),
            Screen::Favorites => {
                self.favorites_state
                    .as_mut()
                    .is_some_and(|favorites| favorites.select(index))
                    && self.open_favorite()
            }
            _ => false,
        };
        if opened {
            self.detail_autoplay = true;
        }
        opened
    }
    pub(crate) fn open_favorites(&mut self) -> bool {
        self.cancel_request();
        let mut records = self.history_db.keeps(0).unwrap_or_default();
        records.extend(self.history_db.keeps(1).unwrap_or_default());
        records.sort_by_key(|record| std::cmp::Reverse(record.create_time));
        let pics: Vec<String> = records
            .iter()
            .map(|record| record.vod_pic.clone().unwrap_or_default())
            .collect();
        let mut favorites = FavoritesState::new(records);
        favorites.filter = super::library::LibraryFilter::from_settings(&self.settings.settings());
        self.favorites_state = Some(favorites);
        self.push_screen(Screen::Favorites);
        self.reset_covers();
        let headers = std::collections::BTreeMap::new();
        for (index, pic) in pics.iter().enumerate() {
            self.enqueue_cover(CoverSlot::Favorite(index), pic, &headers);
        }
        true
    }
    /// 收藏/取消收藏当前详情；返回状态是否变化。
    pub(crate) fn toggle_favorite(&mut self) -> bool {
        let Some(detail) = self.detail.as_ref() else {
            return false;
        };
        let vod = detail.vod().clone();
        if vod.vod_id.is_empty() {
            return false;
        }
        let site = self.current_site.clone();
        self.toggle_vod_favorite(&vod, site.as_ref()).is_some()
    }
    /// 把一部影片写入/移出收藏，并同步详情页、播放页与卡片星标；返回操作后的收藏状态。
    pub(crate) fn toggle_vod_favorite(
        &mut self,
        vod: &pholix_core::model::Vod,
        site: Option<&Site>,
    ) -> Option<bool> {
        if vod.vod_id.is_empty() {
            return None;
        }
        let key = pholix_core::browse::work_key(vod);
        let favorite = !self.history_db.is_favorite(&key);
        if favorite {
            self.history_db
                .set_favorite(&pholix_store::model::KeepRecord {
                    key: key.clone(),
                    site_name: site.map(|site| site.name.clone()),
                    vod_name: Some(vod.vod_name.clone()),
                    vod_pic: Some(vod.vod_pic.clone()),
                    create_time: now_millis(),
                    kind: 0,
                    cid: 0,
                    site_key: site.map(|site| site.key.clone()),
                    vod_id: Some(vod.vod_id.clone()),
                    vod_year: Some(vod.vod_year.clone()),
                    type_name: Some(vod.type_name.clone()),
                });
        } else {
            self.history_db.clear_favorite(&key);
        }
        self.favorites_state = None;
        if let Some(detail) = self.detail.as_mut()
            && pholix_core::browse::work_key(detail.vod()) == key
        {
            detail.set_favorite(favorite);
        }
        if self.history_key == key {
            self.player_favorite = favorite;
        }
        self.sync_card_favorites();
        Some(favorite)
    }
    /// 把本地收藏同步到列表、搜索与首页卡片上的五角星状态。
    pub(crate) fn sync_card_favorites(&mut self) {
        let keys: Vec<String> = self
            .history_db
            .all_keeps()
            .into_iter()
            .filter(|record| record.kind == 0)
            .map(|record| record.key)
            .collect();
        if let Some(list) = self.list.as_mut() {
            list.set_favorites(keys.iter().cloned());
        }
        if let Some(search) = self.search.as_mut() {
            search.set_favorites(keys.iter().cloned());
        }
        self.home.set_favorites(keys);
    }
    /// 卡片扁平下标对应的影片与来源站点（首页海报 / 列表 / 搜索结果）。
    fn card_work_at(&self, index: usize) -> Option<(pholix_core::model::Vod, Option<Site>)> {
        match self.screen {
            Screen::Home if self.home.active_tab() == 0 => {
                let mut offset = 0;
                for shelf in &self.home_shelves {
                    if index < offset + shelf.items.len() {
                        let item = shelf.items.get(index - offset)?;
                        return Some((item.vod.clone(), Some(item.site.clone())));
                    }
                    offset += shelf.items.len();
                }
                None
            }
            Screen::Home => {
                let list = self.list.as_ref()?;
                let vod = list.items().get(index)?.clone();
                let site = list
                    .origin(index)
                    .map(|origin| origin.site.clone())
                    .or_else(|| self.current_site.clone());
                Some((vod, site))
            }
            Screen::Search => {
                let hit = self.search.as_ref()?.hits().get(index)?;
                Some((hit.vod.clone(), Some(hit.site.clone())))
            }
            _ => None,
        }
    }
    /// 卡片左上角五角星：切换该条目的收藏。
    pub(crate) fn toggle_card_favorite(&mut self, index: usize) -> bool {
        let Some((vod, site)) = self.card_work_at(index) else {
            return false;
        };
        self.toggle_vod_favorite(&vod, site.as_ref()).is_some()
    }
    /// 长按卡片：按片名进入搜索页并开始全局搜索。
    pub(crate) fn global_search_card(&mut self, index: usize) -> bool {
        let Some((vod, _)) = self.card_work_at(index) else {
            return false;
        };
        let keyword = vod.vod_name.trim().to_owned();
        self.search_keyword(&keyword)
    }
    /// 打开收藏项：按记录里的来源站点与影片 id 重新拉详情。
    pub(crate) fn open_favorite(&mut self) -> bool {
        self.detail_autoplay = false;
        let Some(record) = self
            .favorites_state
            .as_ref()
            .and_then(FavoritesState::selected)
            .cloned()
        else {
            return false;
        };
        if record.kind == 1 {
            let name = record.vod_name.unwrap_or(record.key);
            return self.play_live_favorite(&name);
        }
        let (Some(site_key), Some(vod_id)) = (record.site_key.as_deref(), record.vod_id.as_deref())
        else {
            return false;
        };
        self.open_detail_by_key(site_key, vod_id)
    }

    /// 用「站点 key + 影片 id」打开详情页并请求详情；收藏与历史共用这一条路。
    fn open_detail_by_key(&mut self, site_key: &str, vod_id: &str) -> bool {
        let Some(site) = self
            .home
            .sites()
            .iter()
            .find(|site| site.key == site_key)
            .cloned()
        else {
            return false;
        };
        self.current_site = Some(site.clone());
        self.detail = None;
        self.detail_sources.clear();
        self.detail_sources_pending = None;
        self.reset_covers();
        self.error = None;
        self.push_screen(Screen::Detail);
        let id = vod_id.to_owned();
        let retry = RetryAction::Detail {
            site: site.clone(),
            id: id.clone(),
        };
        self.set_request(catalog::detail(site, id, self.wake.0.clone()), retry)
    }

    /// 首页「继续观看」卡片：进详情页。
    pub(crate) fn open_home_history_detail(&mut self, index: usize) -> bool {
        let Some(record) = self.home_history_records().into_iter().nth(index) else {
            return false;
        };
        self.open_record_detail(record)
    }

    /// 历史页卡片：进详情页（与首页同一规则，选中的那条）。
    pub(crate) fn open_history_detail(&mut self) -> bool {
        let Some(record) = self
            .history_state
            .as_ref()
            .and_then(HistoryState::selected)
            .cloned()
        else {
            return false;
        };
        self.open_record_detail(record)
    }

    /// 一条历史记录进详情页；老记录缺站点/影片 id 时退回续播，不让点击落空。
    fn open_record_detail(&mut self, record: pholix_store::model::HistoryRecord) -> bool {
        self.detail_autoplay = false;
        match (record.site_key.as_deref(), record.vod_id.as_deref()) {
            (Some(site_key), Some(vod_id)) => self.open_detail_by_key(site_key, vod_id),
            _ => self.play_history_record(record),
        }
    }
}
