//! 直播与节目单：配置源切换、频道起播、EPG 与收藏。

use super::*;

impl AppState {
    /// 收下 Depot 子配置结果；返回状态是否变化。
    /// 频道级 EPG 后台下载结果：更新已打开的节目单行。
    pub(crate) fn poll_epg_state(&mut self) -> bool {
        let Some(epg) = self.epg_state.as_mut() else {
            return false;
        };
        let Some(rx) = epg.pending.take() else {
            return false;
        };
        match rx.try_recv() {
            Ok(programs) => {
                epg.apply_programs(programs);
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                epg.pending = Some(rx);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => false,
        }
    }
    /// 直播换台（TV `moveChannel`）：组内移动；边界按设置跨组或组内环绕。
    pub(crate) fn switch_live_channel(&mut self, forward: bool) -> bool {
        let across = self.settings.settings().live_across;
        let Some(live) = self.live.as_mut() else {
            return false;
        };
        if !live.step_channel(forward, across) {
            return false;
        }
        let Some(channel) = live.selected_channel().cloned() else {
            return false;
        };
        self.start_channel_fresh(channel)
    }
    /// 当前直播频道切到下/上一条线路（TV `switchLine`），循环并提示线路序号。
    pub(crate) fn cycle_live_line(&mut self, next: bool) -> bool {
        if self.screen != Screen::Player || !self.player_from_live {
            return false;
        }
        let Some(channel) = self
            .live
            .as_ref()
            .and_then(LiveState::selected_channel)
            .cloned()
        else {
            return false;
        };
        let len = channel.urls.len();
        if len < 2 {
            return false;
        }
        let step = if next { 1 } else { len - 1 };
        self.live_line = (self.live_line + step) % len;
        let line = self.live_line;
        if !self.start_channel(channel) {
            return false;
        }
        self.subtitle_note =
            pholix_ui::tf!("player.live_line", ("index", &(line + 1)), ("total", &len));
        true
    }
    /// 直播播放失败后换到下一线路（TV `fallbackAfterError`，不循环；已到最后一条返回 `false`）。
    pub(crate) fn next_live_line(&mut self) -> bool {
        let Some(channel) = self
            .live
            .as_ref()
            .and_then(LiveState::selected_channel)
            .cloned()
        else {
            return false;
        };
        let len = channel.urls.len();
        if self.live_line + 1 >= len {
            return false;
        }
        self.live_line += 1;
        let line = self.live_line;
        if !self.start_channel(channel) {
            return false;
        }
        self.subtitle_note =
            pholix_ui::tf!("player.live_line", ("index", &(line + 1)), ("total", &len));
        true
    }
    /// 直播频道起播；切台先停旧播放器，避免叠加解码线程。
    pub(crate) fn play_channel(&mut self) -> bool {
        let Some(channel) = self
            .live
            .as_ref()
            .and_then(LiveState::selected_channel)
            .cloned()
        else {
            return false;
        };
        self.start_channel_fresh(channel)
    }
    /// 直播流结束（TV `LivePlaybackController.playNextProgram`）：当前频道有节目单
    /// 且支持回看时播下一个节目，否则重连当前频道。
    pub(crate) fn play_next_live_program(&mut self) -> bool {
        if !self.player_from_live {
            return false;
        }
        let Some(live) = self.live.as_ref() else {
            return false;
        };
        let Some(channel) = live.selected_channel().cloned() else {
            return false;
        };
        let current_url = channel
            .urls
            .get(self.live_line)
            .or_else(|| channel.urls.first())
            .cloned();
        let now = now_millis();
        let next = pholix_live::epg::find_channel(
            &self.epg,
            &channel.tvg_id,
            &channel.tvg_name,
            &channel.name,
        )
        .and_then(|epg| {
            let current = epg
                .programs
                .iter()
                .position(|program| program.start_ms <= now && now < program.end_ms)?;
            epg.programs.get(current + 1).cloned()
        });
        let catchup = live_catchup(
            &channel,
            live.live().catchup.as_ref(),
            current_url.as_deref().unwrap_or(""),
        );
        if let (Some(next), Some(catchup), Some(url)) = (next, catchup, current_url.as_ref()) {
            let target = catchup.format(url, next.start_ms, next.end_ms);
            if !target.is_empty() {
                let header = channel.headers();
                self.error = None;
                self.player_title = format!("{} · {}", channel.name, next.title);
                self.player_artist.clear();
                self.player_episode_label.clear();
                self.player_artwork.clear();
                self.player_from_live = true;
                self.screen = Screen::Player;
                self.start_player(&target, &header, false);
                return true;
            }
        }
        self.start_channel(channel)
    }
    /// 换到另一个频道时从第一条线路开始。
    pub(crate) fn start_channel_fresh(&mut self, channel: pholix_live::model::Channel) -> bool {
        self.live_line = 0;
        self.start_channel(channel)
    }
    pub(crate) fn start_channel(&mut self, channel: pholix_live::model::Channel) -> bool {
        let Some(url) = channel
            .urls
            .get(self.live_line)
            .or_else(|| channel.urls.first())
            .cloned()
        else {
            return false;
        };
        let header = channel.headers();
        let now = self
            .live
            .as_ref()
            .and_then(|live| live.now_label(&channel.name))
            .unwrap_or_default()
            .to_owned();
        self.error = None;
        self.player_title = channel.name;
        self.player_artist = now;
        self.player_episode_label.clear();
        self.player_artwork.clear();
        self.player_from_live = true;
        self.player_back = Screen::Live;
        // 直播不复用上一部影片的字幕轨与插件弹幕源。
        self.sub_tracks.clear();
        self.resolved_subtitles.clear();
        self.subtitles.clear();
        self.sub_index = 0;
        self.danmaku_sources.clear();
        self.danmaku_tracks.clear();
        self.danmaku_index = 0;
        self.screen = Screen::Player;
        self.start_player(&url, &header, false);
        true
    }
    /// 打开当前频道的节目单；没有 EPG 时也进页面并提示为空。
    pub(crate) fn open_epg(&mut self) -> bool {
        let Some(live) = self.live.as_ref() else {
            return false;
        };
        let Some(channel) = live.selected_channel().cloned() else {
            return false;
        };
        let current_url = channel
            .urls
            .get(self.live_line)
            .or_else(|| channel.urls.first())
            .map_or("", String::as_str);
        let catchup = live_catchup(&channel, live.live().catchup.as_ref(), current_url);
        let has_override = channel.epg.starts_with("http");
        let epg = if has_override {
            None
        } else {
            pholix_live::epg::find_channel(
                &self.epg,
                &channel.tvg_id,
                &channel.tvg_name,
                &channel.name,
            )
        };
        let mut state = EpgState::new(channel.clone(), catchup, epg, now_millis());
        if !current_url.is_empty() {
            state.live_url = current_url.to_owned();
        }
        if has_override {
            let urls = channel_epg_urls(&channel.epg);
            if !urls.is_empty() {
                state.pending = Some(load_channel_epg(
                    urls,
                    channel.tvg_id.clone(),
                    channel.tvg_name.clone(),
                    channel.name.clone(),
                ));
            }
        }
        self.epg_state = Some(state);
        self.screen = Screen::Epg;
        true
    }
    /// 播放节目单选中项：已结束走时移模板，正在播直接起播。
    pub(crate) fn play_epg_selected(&mut self) -> bool {
        let Some(epg) = self.epg_state.as_ref() else {
            return false;
        };
        let Some(row) = epg.selected().cloned() else {
            return false;
        };
        let now = now_millis();
        if row.start_ms > now || epg.live_url.is_empty() {
            return false;
        }
        let url = if let Some(url) = epg.catchup_url(&row) {
            url
        } else if now < row.end_ms {
            epg.live_url.clone()
        } else {
            return false;
        };
        let header = epg.channel.headers();
        self.error = None;
        self.player_title = format!("{} · {}", epg.channel.name, row.title);
        self.player_artist.clear();
        self.player_episode_label.clear();
        self.player_artwork.clear();
        self.player_from_live = true;
        self.player_back = Screen::Epg;
        self.live_line = 0;
        self.screen = Screen::Player;
        self.start_player(&url, &header, false);
        true
    }
    pub(crate) fn toggle_live_favorite(&mut self) -> bool {
        let Some(live) = self.live.as_ref() else {
            return false;
        };
        let Some(name) = live.selected_channel_name() else {
            return false;
        };
        let favorite = !self.history_db.is_favorite(&name);
        if favorite {
            self.history_db
                .set_favorite(&pholix_store::model::KeepRecord {
                    key: name.clone(),
                    site_name: Some(pholix_ui::t!("live.title").to_owned()),
                    vod_name: Some(name.clone()),
                    create_time: now_millis(),
                    kind: 1,
                    ..pholix_store::model::KeepRecord::default()
                });
        } else {
            self.history_db.clear_favorite(&name);
        }
        self.favorites_state = None;
        if let Some(live) = self.live.as_mut() {
            let names = self
                .history_db
                .keeps(1)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|record| record.vod_name)
                .collect::<Vec<_>>();
            live.set_favorites(names);
        }
        favorite
    }
    /// 收藏页里的直播频道直接起播。
    pub(crate) fn play_live_favorite(&mut self, name: &str) -> bool {
        if self.live.is_none() {
            self.load_live_sources();
        }
        let channel = self.live.as_ref().and_then(|live| {
            live.live()
                .groups
                .iter()
                .flat_map(|group| group.channel.iter())
                .find(|channel| channel.name == name)
                .cloned()
        });
        channel.is_some_and(|channel| self.start_channel_fresh(channel))
    }
    /// 拿已解析的 EPG 重算每个频道“正在播”的节目名。
    pub(crate) fn refresh_epg_labels(&mut self) {
        if self.epg.is_empty() {
            return;
        }
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let now = now_millis();
        let mut labels = std::collections::BTreeMap::new();
        for group in &live.live().groups {
            for channel in &group.channel {
                if let Some(program) = pholix_live::epg::current_program(
                    &self.epg,
                    &channel.tvg_id,
                    &channel.tvg_name,
                    &channel.name,
                    now,
                ) {
                    labels.insert(channel.name.clone(), program.title.clone());
                }
            }
        }
        live.set_now(labels);
    }
    /// 首次进入直播时装载配置；启动时已装载则不重复读盘。
    pub(crate) fn load_live_sources(&mut self) -> bool {
        let config_url = self.settings.settings().config_url;
        let Some(load) = load_live(&config_url) else {
            return false;
        };
        self.live_sources = load.config.lives;
        self.live_source = load.index;
        self.live = self
            .live_sources
            .get(self.live_source)
            .cloned()
            .map(LiveState::new);
        self.epg.clear();
        self.epg_pending = None;
        true
    }
    pub(crate) fn apply_live_source_label(&mut self) {
        let total = self.live_sources.len();
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let Some(source) = self.live_sources.get(self.live_source) else {
            return;
        };
        let name = if source.name.is_empty() {
            source.url.as_str()
        } else {
            source.name.as_str()
        };
        live.set_source(name, self.live_source, total);
    }
    /// 切换直播配置源；未内联频道的源在首次切换时下载。
    pub(crate) fn switch_live_source(&mut self, step: i32) -> bool {
        let Some(index) = self.live_source_step(step) else {
            return false;
        };
        self.load_live_source_at(index);
        if self
            .live_sources
            .get(index)
            .is_none_or(|live| live.groups.is_empty())
        {
            return false;
        }
        self.live_source = index;
        self.live = Some(LiveState::new(self.live_sources[index].clone()));
        self.epg.clear();
        self.epg_pending = None;
        self.enter_live();
        true
    }
    /// 目标源下标；只有一个源或没变化时返回 None。
    pub(crate) fn live_source_step(&self, step: i32) -> Option<usize> {
        let total = self.live_sources.len();
        if total < 2 {
            return None;
        }
        let index = (self.live_source as i32 + step).rem_euclid(total as i32) as usize;
        (index != self.live_source).then_some(index)
    }
    /// 源配置若还没有内联频道，先取回文本并解析。
    pub(crate) fn load_live_source_at(&mut self, index: usize) {
        let Some(live) = self.live_sources.get_mut(index) else {
            return;
        };
        if !live.groups.is_empty() {
            return;
        }
        let name = live.name.clone();
        let epg = live.epg.clone();
        if let Some(text) = fetch_live_source(live) {
            pholix_live::parser::parse_source(live, &text);
            if live.name.is_empty() {
                live.name = name;
            }
            if live.epg.is_empty() {
                live.epg = epg;
            }
        }
    }
    /// 进入直播页：源标签、收藏台、EPG 与封面。
    pub(crate) fn enter_live(&mut self) {
        self.apply_live_source_label();
        self.load_live_favorites();
        self.queue_live_epg();
        self.refresh_epg_labels();
        self.epg_tick = 0.0;
        self.reset_covers();
        self.queue_live_covers();
    }
    /// 收藏的直播台名同步到当前源。
    pub(crate) fn load_live_favorites(&mut self) {
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let names = self
            .history_db
            .keeps(1)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|record| record.vod_name)
            .collect::<Vec<_>>();
        live.set_favorites(names);
    }
    /// EPG 尚未加载时按当前源排一次下载。
    pub(crate) fn queue_live_epg(&mut self) {
        if !self.epg.is_empty() || self.epg_pending.is_some() {
            return;
        }
        let Some(live) = self.live.as_ref() else {
            return;
        };
        let urls = epg_urls(live.live());
        if urls.is_empty() {
            return;
        }
        self.epg_pending = Some(load_epg(urls));
    }
    pub(crate) fn open_live(&mut self) -> bool {
        if self.live.is_none() {
            self.load_live_sources();
        }
        self.screen = Screen::Live;
        self.enter_live();
        true
    }
}
