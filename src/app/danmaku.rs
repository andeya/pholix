//! 弹幕：轨切换、插件/手工搜索与注入。

use super::*;

/// 把弹幕条目映射为通用弹幕组件的输入项。
pub(crate) fn danmaku_items(
    entries: &[pholix_danmaku::Entry],
) -> Vec<pholix_ui::player::PlayerDanmakuItem<'_>> {
    entries
        .iter()
        .map(|entry| pholix_ui::player::PlayerDanmakuItem {
            time: entry.time,
            mode: entry.mode,
            size: entry.size,
            color: entry.color,
            text: &entry.text,
        })
        .collect()
}

/// 按设置的滚动秒数预计算每条弹幕的滚动轨道（组件逐帧按轨道定位）。
pub(crate) fn danmaku_lane_plan(entries: &[pholix_danmaku::Entry], seconds: f64) -> Vec<usize> {
    let items = danmaku_items(entries);
    pholix_ui::player::danmaku::lane_plan(&items, seconds)
}

/// 当前帧可见弹幕的时间窗口（条目已按时间升序）。
///
/// 与组件 [`pholix_ui::player::danmaku::danmaku`] 的取窗规则一致：只映射在屏与即将
/// 上屏的条目，避免 30fps 重绘时把整部片子的弹幕都映射成组件项。
pub(crate) fn danmaku_window(
    entries: &[pholix_danmaku::Entry],
    now: f64,
    seconds: f64,
) -> (usize, usize) {
    let end = entries.partition_point(|entry| entry.time <= now);
    let start = entries[..end]
        .partition_point(|entry| entry.time < now - seconds)
        .max(end.saturating_sub(pholix_ui::player::danmaku::MAX_ON_SCREEN));
    (start, end)
}

impl AppState {
    /// 起播时拉弹幕；优先用插件下发的弹幕源，其次按播放地址识别平台。
    pub(crate) fn load_danmaku(&mut self, source: &str) {
        self.danmaku.clear();
        self.danmaku_lanes.clear();
        self.danmaku_pending = None;
        self.danmaku_stream = None;
        self.danmaku_fallback = source.to_owned();
        let target = self
            .danmaku_tracks
            .get(self.danmaku_index)
            .cloned()
            .unwrap_or_else(|| danmaku_target(&self.danmaku_sources, source).to_owned());
        #[cfg(not(target_arch = "wasm32"))]
        if target.starts_with("spider://") {
            self.danmaku_stream = catalog::live_danmaku(&target, self.wake.0.clone());
            return;
        }
        self.danmaku_pending = catalog::danmaku(target, self.wake.0.clone());
    }
    /// 记录插件下发的弹幕源；关闭「加载弹幕」时忽略。
    pub(crate) fn set_danmaku_sources(&mut self, sources: Vec<Danmaku>) {
        if self.settings.settings().danmaku_load {
            self.danmaku_sources = sources;
        } else {
            self.danmaku_sources.clear();
        }
    }
    /// 按 `danmaku_sources` 顺序重建可识别的弹幕轨，并选中第一条。
    pub(crate) fn rebuild_danmaku_tracks(&mut self) {
        self.danmaku_tracks = self
            .danmaku_sources
            .iter()
            .map(|item| item.url.clone())
            .filter(|url| is_danmaku_source(url))
            .collect();
        self.danmaku_index = 0;
    }
    /// 有效弹幕库地址：设置页填写优先，其次配置里的 `danmaku`。
    pub(crate) fn effective_danmaku_api(&self) -> String {
        let prefs = self.settings.settings();
        pholix_danmaku::search::effective_api_url(&prefs.danmaku_api_url, &self.config_danmaku)
    }
    /// 起播时自动搜索弹幕库。
    pub(crate) fn start_danmaku_search(&mut self) {
        self.danmaku_search = None;
        self.danmaku_search_key = None;
        if self.player_from_live {
            return;
        }
        let prefs = self.settings.settings();
        if !prefs.danmaku_load || !prefs.danmaku_auto {
            return;
        }
        if self.current_site.as_ref().and_then(|site| site.danmaku) == Some(0) {
            return;
        }
        let api_url = self.effective_danmaku_api();
        if api_url.is_empty() || self.player_title.is_empty() {
            return;
        }
        let episode = self
            .detail
            .as_ref()
            .and_then(DetailState::selected_episode)
            .map(|episode| episode.name.clone())
            .unwrap_or_default();
        let (name, episode) = danmaku_search_terms(&self.player_title, &episode);
        let key = (self.history_key.clone(), self.episode_url.clone());
        let Some(rx) = catalog::search_danmaku(api_url, name, episode, self.wake.0.clone()) else {
            return;
        };
        self.danmaku_search_key = Some(key);
        self.danmaku_search = Some(rx);
    }
    /// 收下弹幕库搜索结果：只取首条可识别源；插件源优先时追加而不切换。
    pub(crate) fn apply_danmaku_search(
        &mut self,
        result: Result<Vec<pholix_danmaku::search::ApiItem>, String>,
    ) {
        let Some((history_key, episode_url)) = self.danmaku_search_key.take() else {
            return;
        };
        if self.screen != Screen::Player
            || self.player_from_live
            || self.history_key != history_key
            || self.episode_url != episode_url
        {
            return;
        }
        let Ok(items) = result else {
            return;
        };
        let Some(item) = items
            .into_iter()
            .find(|item| !item.is_empty() && is_danmaku_source(item.url.trim()))
        else {
            return;
        };
        let source = Danmaku {
            name: item.name.trim().to_owned(),
            url: item.url.trim().to_owned(),
        };
        if self.settings.settings().danmaku_spider_first && !self.danmaku_sources.is_empty() {
            if !self
                .danmaku_sources
                .iter()
                .any(|existing| existing.url == source.url)
            {
                self.danmaku_sources.push(source);
                self.rebuild_danmaku_tracks();
            }
            return;
        }
        self.danmaku_sources
            .retain(|existing| existing.url != source.url);
        self.danmaku_sources.insert(0, source);
        self.rebuild_danmaku_tracks();
        let fallback = self.danmaku_fallback.clone();
        self.load_danmaku(&fallback);
    }
    /// 打开播放页的手动弹幕搜索；直播与无媒体时不开。
    pub(crate) fn open_danmaku_search(&mut self) -> bool {
        if self.screen != Screen::Player || self.player_from_live || self.media.is_none() {
            return false;
        }
        self.text_edit = None;
        self.danmaku_manual = None;
        self.danmaku_search_page = Some(DanmakuSearchState::new(
            &self.player_title,
            &self.player_artist,
        ));
        self.screen = Screen::DanmakuSearch;
        true
    }
    /// 执行弹幕搜索页交回的动作；返回状态是否变化。
    pub(crate) fn handle_danmaku_search_action(&mut self, action: DanmakuSearchAction) -> bool {
        match action {
            DanmakuSearchAction::Search { keyword, episode } => {
                self.start_manual_danmaku_search(&keyword, &episode)
            }
            DanmakuSearchAction::Select(item) => self.select_manual_danmaku(&item),
            DanmakuSearchAction::Settings => self.open_danmaku_api_setting(),
        }
    }
    /// 弹幕库地址设置：复用设置页的单行文本编辑，保存后回到弹幕搜索页。
    pub(crate) fn open_danmaku_api_setting(&mut self) -> bool {
        self.text_edit = Some(TextSettingState::danmaku_api_url(
            &self.settings.settings().danmaku_api_url,
        ));
        true
    }
    /// 发起手动弹幕库搜索：无地址时先打开地址设置，保持一致。
    pub(crate) fn start_manual_danmaku_search(&mut self, keyword: &str, episode: &str) -> bool {
        let keyword = keyword.trim();
        if keyword.is_empty() {
            if let Some(page) = self.danmaku_search_page.as_mut() {
                page.set_note(pholix_ui::t!("danmaku_search.keyword_required"));
            }
            return true;
        }
        let api_url = self.effective_danmaku_api();
        if api_url.is_empty() {
            if let Some(page) = self.danmaku_search_page.as_mut() {
                page.set_note(pholix_ui::t!("danmaku_search.err_no_api"));
            }
            return self.open_danmaku_api_setting();
        }
        let (name, episode) = danmaku_search_terms(keyword, episode.trim());
        let Some(rx) = catalog::search_danmaku(api_url, name, episode, self.wake.0.clone()) else {
            if let Some(page) = self.danmaku_search_page.as_mut() {
                page.set_note(pholix_ui::t!("danmaku_search.err_start"));
            }
            return true;
        };
        self.danmaku_manual = Some(rx);
        if let Some(page) = self.danmaku_search_page.as_mut() {
            page.begin_search();
        }
        true
    }
    /// 手动选中一条弹幕库结果：取消自动搜索，放到首位并切换过去。
    pub(crate) fn select_manual_danmaku(&mut self, item: &pholix_danmaku::search::ApiItem) -> bool {
        let url = item.url.trim();
        if url.is_empty() || !is_danmaku_source(url) {
            if let Some(page) = self.danmaku_search_page.as_mut() {
                page.set_note(pholix_ui::t!("danmaku_search.err_unsupported"));
            }
            return true;
        }
        self.danmaku_search = None;
        self.danmaku_search_key = None;
        self.danmaku_manual = None;
        let source = Danmaku {
            name: item.label().to_owned(),
            url: url.to_owned(),
        };
        self.danmaku_sources
            .retain(|existing| existing.url != source.url);
        self.danmaku_sources.insert(0, source);
        self.rebuild_danmaku_tracks();
        let fallback = self.danmaku_fallback.clone();
        self.load_danmaku(&fallback);
        self.danmaku_search_page = None;
        self.text_edit = None;
        self.screen = Screen::Player;
        true
    }
    /// 多条插件弹幕源时给出「序号/总数」，供播放页按钮显示。
    pub(crate) fn danmaku_track_label(&self) -> Option<String> {
        (self.danmaku_tracks.len() > 1).then(|| {
            pholix_ui::tf!(
                "player.danmaku_track_n",
                ("index", &(self.danmaku_index + 1)),
                ("total", &self.danmaku_tracks.len())
            )
        })
    }
    /// 切到下一个插件弹幕源；不足两个时返回 `false`。
    pub(crate) fn cycle_danmaku(&mut self) -> bool {
        if self.danmaku_tracks.len() < 2 {
            return false;
        }
        self.danmaku_index = (self.danmaku_index + 1) % self.danmaku_tracks.len();
        let source = self.danmaku_fallback.clone();
        self.load_danmaku(&source);
        true
    }
    /// 把遥控端发来的弹幕立即插入当前播放时间；没有播放器或不在播放页时忽略。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn inject_danmaku(&mut self, payload: &str) -> bool {
        if self.screen != Screen::Player {
            return false;
        }
        let Some(now) = self.media.as_ref().map(Player::time) else {
            return false;
        };
        let Some(entry) = pholix_danmaku::parse_inline(payload) else {
            return false;
        };
        self.push_log(pholix_ui::tf!("log.remote_danmaku", ("text", &entry.text)));
        insert_inline_danmaku(&mut self.danmaku, entry, now);
        self.danmaku_lanes =
            danmaku_lane_plan(&self.danmaku, f64::from(self.settings.danmaku_seconds()));
        true
    }
}
