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
    /// 直播换台：组内移动；边界按设置跨组或组内环绕。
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
    /// 当前直播频道切到下/上一条线路，循环并提示线路序号。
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
    /// 直播播放失败后换到下一线路（不循环；已到最后一条返回 `false`）。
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
    /// 直播流结束：当前频道有节目单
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
        if self.screen != Screen::Player {
            self.player_back = self.screen;
        }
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
            self.start_live_load();
            return false;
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
            if let Some(live) = self.live.as_mut() {
                live.set_programs(Vec::new());
            }
            return;
        }
        {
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
        self.refresh_live_programs();
    }
    /// 刷新当前选中频道的节目单列（直播页 `epgData`）。
    pub(crate) fn refresh_live_programs(&mut self) {
        let Some(channel) = self
            .live
            .as_ref()
            .and_then(LiveState::selected_channel)
            .cloned()
        else {
            return;
        };
        let now = now_millis();
        let programs = pholix_live::epg::find_channel(
            &self.epg,
            &channel.tvg_id,
            &channel.tvg_name,
            &channel.name,
        )
        .map(|epg| {
            epg.programs
                .iter()
                .map(|program| ProgramPreview {
                    time: format!(
                        "{}–{}",
                        pholix_live::epg::format_clock(program.start_ms),
                        pholix_live::epg::format_clock(program.end_ms)
                    ),
                    title: program.title.clone(),
                    live: program.start_ms <= now && now < program.end_ms,
                })
                .collect()
        })
        .unwrap_or_default();
        if let Some(live) = self.live.as_mut() {
            live.set_programs(programs);
        }
    }
    /// 异步开始加载直播配置（首次进入 / 刷新 / 重试）；立即返回，结果由 [`Self::poll_live`] 落地。
    pub(crate) fn start_live_load(&mut self) -> bool {
        if self.live_pending.is_some() {
            return false;
        }
        self.live_loading = true;
        self.live_error = None;
        let config_url = self.settings.settings().config_url;
        #[cfg(not(target_arch = "wasm32"))]
        {
            let wake = self.wake.0.clone();
            let (tx, rx) = mpsc::channel();
            let spawned = std::thread::Builder::new()
                .name("pholix-live".to_owned())
                .spawn(move || {
                    let _ = tx.send(LiveEvent::Config(load_live(&config_url).map(Box::new)));
                    if let Some(wake) = wake {
                        wake();
                    }
                })
                .is_ok();
            if spawned {
                self.live_pending = Some(rx);
            } else {
                self.live_loading = false;
                self.live_error = Some(pholix_ui::t!("live.load_failed").to_owned());
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let event = LiveEvent::Config(load_live(&config_url).map(Box::new));
            self.apply_live_event(event);
        }
        true
    }
    /// 轮询直播后台任务（配置加载或切换源）；返回显示是否变化。
    pub(crate) fn poll_live(&mut self) -> bool {
        let Some(rx) = &self.live_pending else {
            return false;
        };
        match rx.try_recv() {
            Ok(event) => self.apply_live_event(event),
            Err(std::sync::mpsc::TryRecvError::Empty) => false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.live_pending = None;
                self.live_loading = false;
                self.live_error = Some(pholix_ui::t!("live.load_failed").to_owned());
                true
            }
        }
    }
    /// 把直播后台任务结果并入状态。
    pub(crate) fn apply_live_event(&mut self, event: LiveEvent) -> bool {
        self.live_pending = None;
        self.live_loading = false;
        match event {
            LiveEvent::Config(Some(load)) => {
                let load = *load;
                self.live_error = None;
                self.live_sources = load.config.lives;
                self.live_source = load.index;
                self.live = self
                    .live_sources
                    .get(self.live_source)
                    .cloned()
                    .map(LiveState::new);
                self.epg.clear();
                self.epg_pending = None;
                if self.screen == Screen::Live {
                    self.enter_live();
                } else if self.screen == Screen::Home
                    && self
                        .live_sources
                        .get(self.live_source)
                        .is_some_and(|live| live.boot)
                {
                    self.open_live();
                }
            }
            LiveEvent::Config(None) => {
                if self.live.is_none() {
                    self.live_error = Some(pholix_ui::t!("live.load_failed").to_owned());
                }
            }
            LiveEvent::Source { index, live } => match live {
                Some(live) => {
                    let live = *live;
                    if let Some(slot) = self.live_sources.get_mut(index) {
                        *slot = live.clone();
                    } else if index == self.live_sources.len() {
                        self.live_sources.push(live.clone());
                    }
                    self.live_source = index;
                    self.live = Some(LiveState::new(live));
                    self.epg.clear();
                    self.epg_pending = None;
                    self.live_error = None;
                    self.enter_live();
                }
                None => self.live_error = Some(pholix_ui::t!("live.load_failed").to_owned()),
            },
        }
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
    /// 切换直播配置源；已内联频道立刻切换，未下载的源后台拉取。
    pub(crate) fn switch_live_source(&mut self, step: i32) -> bool {
        if self.live_pending.is_some() {
            return false;
        }
        let Some(index) = self.live_source_step(step) else {
            return false;
        };
        let Some(target) = self.live_sources.get(index).cloned() else {
            return false;
        };
        if !target.groups.is_empty() {
            self.live_source = index;
            self.live = Some(LiveState::new(target));
            self.epg.clear();
            self.epg_pending = None;
            self.enter_live();
            return true;
        }
        self.live_loading = true;
        self.live_error = None;
        match spawn_live_source(index, target, self.wake.0.clone()) {
            Some(rx) => self.live_pending = Some(rx),
            None => {
                self.live_loading = false;
                self.live_error = Some(pholix_ui::t!("live.load_failed").to_owned());
            }
        }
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
        self.cancel_request();
        self.error = None;
        self.screen = Screen::Live;
        if self.live.is_none() && !self.live_loading {
            if self.live_sources.is_empty() {
                self.start_live_load();
            } else {
                self.live = self
                    .live_sources
                    .get(self.live_source)
                    .cloned()
                    .map(LiveState::new);
            }
        }
        if self.live.is_some() && !self.live_loading {
            self.enter_live();
        }
        true
    }
}

/// 解析成功的直播配置与默认选中源。
pub(crate) struct LiveLoad {
    pub(crate) config: pholix_live::config::LiveConfig,
    pub(crate) index: usize,
}

/// 直播后台任务结果：完整配置加载，或切换源时的单源频道下载。
pub(crate) enum LiveEvent {
    Config(Option<Box<LiveLoad>>),
    Source {
        index: usize,
        live: Option<Box<pholix_live::model::Live>>,
    },
}

/// 直播 depot 的第一条子配置地址；非 depot JSON 返回 `None`。
pub(crate) fn live_depot_url(text: &str) -> Option<String> {
    let object: serde_json::Value = serde_json::from_str(text).ok()?;
    let urls = object.get("urls")?;
    let depots: Vec<pholix_core::config::Depot> = serde_json::from_value(urls.clone()).ok()?;
    depots
        .into_iter()
        .map(|depot| depot.url)
        .find(|url| !url.trim().is_empty())
}

/// 读取直播配置文本：http(s) 走网络，其余当本地路径。
pub(crate) fn read_live_text(source: &str) -> Option<String> {
    let fetch_source = catalog::convert_url(source);
    if fetch_source.starts_with("http://") || fetch_source.starts_with("https://") {
        catalog::fetch_text(&fetch_source)
    } else {
        std::fs::read_to_string(source).ok()
    }
}

/// 直播源文本：`api` 非空走 JS 插件 `liveContent(url)`，否则按 `live.url` 下载。
pub(crate) fn fetch_live_source(live: &pholix_live::model::Live) -> Option<String> {
    if !live.api.is_empty() {
        return catalog::live_content(live)
            .ok()
            .filter(|text| !text.is_empty());
    }
    let url = catalog::convert_url(&live.url);
    if url.starts_with("http://") || url.starts_with("https://") {
        catalog::fetch_text_with_headers(&url, &live.headers())
    } else {
        None
    }
}

/// 后台拉取一个尚未内联频道的直播源并解析频道。
#[cfg(not(target_arch = "wasm32"))]
fn spawn_live_source(
    index: usize,
    mut live: pholix_live::model::Live,
    wake: Option<Waker>,
) -> Option<Receiver<LiveEvent>> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("pholix-live-source".to_owned())
        .spawn(move || {
            let name = live.name.clone();
            let epg = live.epg.clone();
            let mut result = None;
            if let Some(text) = fetch_live_source(&live) {
                pholix_live::parser::parse_source(&mut live, &text);
                if live.name.is_empty() {
                    live.name = name;
                }
                if live.epg.is_empty() {
                    live.epg = epg;
                }
                if !live.groups.is_empty() {
                    result = Some(Box::new(live));
                }
            }
            let _ = tx.send(LiveEvent::Source {
                index,
                live: result,
            });
            if let Some(wake) = wake {
                wake();
            }
        })
        .ok()?;
    Some(rx)
}

/// 浏览器无后台线程：就绪后一次性返回结果。
#[cfg(target_arch = "wasm32")]
fn spawn_live_source(
    index: usize,
    mut live: pholix_live::model::Live,
    wake: Option<Waker>,
) -> Option<Receiver<LiveEvent>> {
    let mut result = None;
    if let Some(text) = fetch_live_source(&live) {
        pholix_live::parser::parse_source(&mut live, &text);
        if !live.groups.is_empty() {
            result = Some(Box::new(live));
        }
    }
    let (tx, rx) = mpsc::channel();
    tx.send(LiveEvent::Source {
        index,
        live: result,
    })
    .ok()?;
    if let Some(wake) = wake {
        wake();
    }
    Some(rx)
}

/// 直播源：`PHOLIX_LIVE` 可为 URL 或本地路径；再回退到约定的本地文件。
pub(crate) fn load_live(config_url: &str) -> Option<LiveLoad> {
    let mut sources = Vec::new();
    if let Ok(source) = std::env::var("PHOLIX_LIVE") {
        sources.push(source);
    }
    #[cfg(target_arch = "wasm32")]
    {
        if let Some(source) = web_query_param("live") {
            sources.push(source);
        }
        if let Some(source) = web_config_url() {
            sources.push(source);
        }
    }
    if !config_url.trim().is_empty() {
        sources.push(config_url.trim().to_owned());
    }
    sources.extend([
        "live.m3u".to_owned(),
        "live.json".to_owned(),
        "/sdcard/Android/data/dev.pholix.app/files/live.m3u".to_owned(),
        "/sdcard/Android/data/dev.pholix.app/files/live.json".to_owned(),
        "/sdcard/pholix-live.m3u".to_owned(),
        "/sdcard/pholix-live.json".to_owned(),
        "/data/local/tmp/pholix-live.m3u".to_owned(),
        "/data/local/tmp/pholix-live.json".to_owned(),
    ]);
    if let Ok(source) = std::env::var("PHOLIX_CONFIG") {
        sources.push(source);
    }
    sources.extend(["config.json".to_owned()]);
    let mut seen = std::collections::HashSet::new();
    sources.retain(|source| seen.insert(source.clone()));
    for source in sources {
        let mut source = source;
        let Some(mut text) = read_live_text(&source) else {
            continue;
        };
        // 直播配置也可以是 `urls` 列表，取第一条子配置。
        for _ in 0..3 {
            let Some(depot) = live_depot_url(&text) else {
                break;
            };
            let Some(next) = read_live_text(&depot) else {
                break;
            };
            source = depot;
            text = next;
        }
        let Some((mut config, index)) = live_from_text(&source, &text) else {
            continue;
        };
        if config.lives.is_empty() {
            continue;
        }
        // 配置里的 `./list.txt`、`./js/xxx.js` 等相对地址按配置地址解析。
        let base = config_base_url(&source);
        for live in &mut config.lives {
            live.url = resolve_config_url(base.as_deref(), &live.url);
            live.api = resolve_config_url(base.as_deref(), &live.api);
        }
        let top_epg = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|object| {
                object
                    .get("epg")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned)
            });
        // 先应用直播配置级网络设置，再下载内联地址与后续 EPG/台标。
        catalog::configure_live(&config);
        let order: Vec<usize> = (0..config.lives.len())
            .map(|offset| (index + offset) % config.lives.len())
            .take(3)
            .collect();
        let mut chosen = None;
        for candidate in order {
            let mut live = config.lives[candidate].clone();
            if live.groups.is_empty()
                && let Some(inner) = fetch_live_source(&live)
            {
                pholix_live::parser::parse_source(&mut live, &inner);
            }
            if live.groups.is_empty() {
                continue;
            }
            if live.epg.is_empty() {
                // 部分直播配置只在顶层给 `epg`，选中源里没有。
                if let Some(epg) = &top_epg {
                    live.epg.clone_from(epg);
                }
            }
            config.lives[candidate] = live;
            chosen = Some(candidate);
            break;
        }
        let Some(index) = chosen else {
            continue;
        };
        config.home = index;
        return Some(LiveLoad { config, index });
    }
    catalog::configure_live(&pholix_live::config::LiveConfig::default());
    None
}

/// 直播配置文本：`lives` JSON 保留全部源与顶层网络字段，其余按 M3U/TXT 解析成单源。
pub(crate) fn live_from_text(
    source: &str,
    text: &str,
) -> Option<(pholix_live::config::LiveConfig, usize)> {
    if let Ok(object) = serde_json::from_str::<serde_json::Value>(text)
        && let Some(object) = object.as_object()
        && object.contains_key("lives")
    {
        let config = pholix_live::config::LiveConfig::from_object(
            object,
            object
                .get("spider")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default(),
        );
        let index = config.home.min(config.lives.len().saturating_sub(1));
        return (!config.lives.is_empty()).then_some((config, index));
    }
    let mut live = pholix_live::model::Live {
        name: source.to_owned(),
        url: source.to_owned(),
        ..pholix_live::model::Live::default()
    };
    pholix_live::parser::parse(&mut live, text);
    Some((
        pholix_live::config::LiveConfig {
            lives: vec![live],
            ..pholix_live::config::LiveConfig::default()
        },
        0,
    ))
}

/// EPG 地址：`PHOLIX_EPG` 优先，其次 M3U 的 `tvg-url`；逗号分隔。
///
/// 直播源自带的 EPG 只取不含 `{` 且含 `xml`/`gz` 的条目，
/// 模板地址留给频道级 EPG 展开。
pub(crate) fn epg_urls(live: &pholix_live::model::Live) -> Vec<String> {
    let env = std::env::var("PHOLIX_EPG").unwrap_or_default();
    if env.trim().is_empty() {
        parse_epg_urls(&live.epg, true)
    } else {
        parse_epg_urls(env.trim(), false)
    }
}

pub(crate) fn parse_epg_urls(source: &str, xml_only: bool) -> Vec<String> {
    source
        .split(',')
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .filter(|url| {
            !xml_only || (!url.contains('{') && (url.contains("xml") || url.contains("gz")))
        })
        .map(catalog::convert_url)
        .filter(|url| url.starts_with("http://") || url.starts_with("https://"))
        .collect()
}

/// 频道级 EPG 地址：支持 `{date}` 模板（昨天/今天/明天），只保留 HTTP(S)。
pub(crate) fn channel_epg_urls(source: &str) -> Vec<String> {
    pholix_live::epg::expand_date_urls(source)
        .into_iter()
        .map(|url| catalog::convert_url(url.trim()))
        .filter(|url| url.starts_with("http://") || url.starts_with("https://"))
        .collect()
}

/// 无时移配置且当前线路含 `/PLTV/` 时回退 PLTV 预设；
/// 配置了 `regex` 时只有当前线路匹配才可用。
pub(crate) fn live_catchup(
    channel: &pholix_live::model::Channel,
    live_catchup: Option<&pholix_live::model::Catchup>,
    url: &str,
) -> Option<pholix_live::model::Catchup> {
    let mut catchup = pholix_live::model::Catchup::decide(
        channel.catchup.clone().unwrap_or_default(),
        live_catchup.cloned().unwrap_or_default(),
    )
    .unwrap_or_default();
    if catchup.is_empty() && url.contains("/PLTV/") {
        catchup = pholix_live::model::Catchup::pltv();
    }
    if catchup.is_empty() {
        return None;
    }
    if catchup.regex.is_empty() || catchup.matches(url) {
        Some(catchup)
    } else {
        None
    }
}

/// 逐 URL 抓取节目单并匹配频道；两平台共用（仅线程模型不同）。
fn collect_programs(
    urls: Vec<String>,
    tvg_id: &str,
    tvg_name: &str,
    name: &str,
) -> Vec<pholix_live::epg::Program> {
    let offset = pholix_live::epg::local_offset_minutes();
    let mut programs = Vec::new();
    for url in urls {
        if let Some(text) = catalog::fetch_text(&url)
            && let Some(channels) = pholix_live::epg::parse_auto(&text, offset)
        {
            let matched = pholix_live::epg::find_channel(&channels, tvg_id, tvg_name, name)
                .or_else(|| {
                    (channels.len() == 1
                        && channels[0].id.is_empty()
                        && channels[0].display_names.is_empty())
                    .then(|| &channels[0])
                });
            if let Some(channel) = matched {
                programs.extend(channel.programs.iter().cloned());
            }
        }
    }
    programs.sort_by_key(|program| program.start_ms);
    programs
}

/// 下载并匹配频道级 EPG；JSON 节目单没有频道 id 时直接取唯一频道。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn load_channel_epg(
    urls: Vec<String>,
    tvg_id: String,
    tvg_name: String,
    name: String,
) -> Receiver<Vec<pholix_live::epg::Program>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let programs = collect_programs(urls, &tvg_id, &tvg_name, &name);
        let _ = tx.send(programs);
    });
    rx
}

/// 浏览器单线程：就地下载并解析频道级 EPG。
#[cfg(target_arch = "wasm32")]
pub(crate) fn load_channel_epg(
    urls: Vec<String>,
    tvg_id: String,
    tvg_name: String,
    name: String,
) -> Receiver<Vec<pholix_live::epg::Program>> {
    let programs = collect_programs(urls, &tvg_id, &tvg_name, &name);
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = tx.send(programs);
    rx
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn load_epg(urls: Vec<String>) -> Receiver<Vec<pholix_live::epg::EpgChannel>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let offset = pholix_live::epg::local_offset_minutes();
        let mut channels = Vec::new();
        for url in urls {
            if let Some(xml) = catalog::fetch_text(&url)
                && let Some(mut parsed) = pholix_live::epg::parse(&xml, offset)
            {
                channels.append(&mut parsed);
            }
        }
        let _ = tx.send(channels);
    });
    rx
}

/// 浏览器单线程：就地解析后放进已完成的 channel。
#[cfg(target_arch = "wasm32")]
pub(crate) fn load_epg(urls: Vec<String>) -> Receiver<Vec<pholix_live::epg::EpgChannel>> {
    let offset = pholix_live::epg::local_offset_minutes();
    let mut channels = Vec::new();
    for url in urls {
        if let Some(xml) = catalog::fetch_text(&url)
            && let Some(mut parsed) = pholix_live::epg::parse(&xml, offset)
        {
            channels.append(&mut parsed);
        }
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = tx.send(channels);
    rx
}
