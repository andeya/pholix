//! 启动与配置装配：读写配置、选中站点/解析器与首屏状态。

use super::*;

impl AppState {
    pub(crate) fn with_home(home: HomeState) -> Self {
        let prefs = load_settings();
        pholix_ui::i18n::apply_language(&prefs.language);
        let pending_subtitle_font = load_subtitle_font(&prefs.subtitle_font_file);
        let pending_danmaku_font = load_subtitle_font(&prefs.danmaku_font_file);
        if !prefs.user_agent.trim().is_empty() {
            apply_user_agent(&prefs.user_agent);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let (dialog_tx, dialog_rx) = mpsc::channel();
        #[cfg(target_arch = "wasm32")]
        let (_, dialog_rx) = mpsc::channel();
        #[cfg(not(target_arch = "wasm32"))]
        let (web_tx, web_rx) = mpsc::channel();
        #[cfg(target_arch = "wasm32")]
        let (_, web_rx) = mpsc::channel();
        #[cfg(not(target_arch = "wasm32"))]
        let (spider_tx, spider_rx) = mpsc::channel();
        #[cfg(target_arch = "wasm32")]
        let (_, spider_rx) = mpsc::channel();
        let (report_tx, report_rx) = mpsc::channel();
        let live_load = load_live(&prefs.config_url);
        let live_source = live_load.as_ref().map_or(0, |load| load.index);
        let live_sources = live_load.map(|load| load.config.lives).unwrap_or_default();
        let mut state = Self {
            screen: Screen::Home,
            home,
            home_menu: None,
            home_clock_min: 0,
            depot: None,
            parses: Vec::new(),
            web_parse: None,
            web_parse_header: std::collections::BTreeMap::new(),
            #[cfg(any(
                target_os = "macos",
                target_os = "windows",
                target_os = "linux",
                target_os = "ios"
            ))]
            web_parse_probe: None,
            config_flags: Vec::new(),
            config_danmaku: String::new(),
            browse: BrowseState::default(),
            list: None,
            detail: None,
            picker: None,
            cover_epoch: 0,
            cover_queue: std::collections::VecDeque::new(),
            cover_pending: None,
            live: live_sources.get(live_source).cloned().map(LiveState::new),
            live_sources,
            live_source,
            current_site: None,
            current_category: None,
            pending: None,
            list_page: 1,
            list_pages: 0,
            list_append: false,
            taps: pholix_ui::Taps::new(),
            error: None,
            logs: std::collections::VecDeque::new(),
            player_title: String::new(),
            player_artist: String::new(),
            player_episode_label: String::new(),
            player_artwork: String::new(),
            player_from_live: false,
            player_more: false,
            pending_external_play: None,
            #[cfg(not(target_arch = "wasm32"))]
            media_key: String::new(),
            epg: Vec::new(),
            epg_state: None,
            epg_pending: None,
            epg_tick: 0.0,
            player_back: Screen::Detail,
            play_rate: prefs.speed,
            subtitles: Vec::new(),
            sub_tracks: Vec::new(),
            sub_index: 0,
            subtitle_pending: None,
            translation_task: None,
            translation_progress_shown: (0, 0),
            translation_cache: Vec::new(),
            subtitle_search: None,
            subtitle_more: None,
            subtitle_note: String::new(),
            subtitle_font_family: None,
            danmaku_font_family: None,
            pending_subtitle_font,
            pending_danmaku_font,
            pending_font_pick: None,
            local_subtitles: std::collections::BTreeMap::new(),
            resolved_subtitles: std::collections::BTreeMap::new(),
            subtitle_delay: 0.0,
            subtitle_on: prefs.subtitle,
            playback_report: None,
            report_item: None,
            report_site: None,
            report_tx,
            report_rx,
            danmaku: Vec::new(),
            danmaku_lanes: Vec::new(),
            danmaku_sources: Vec::new(),
            danmaku_tracks: Vec::new(),
            danmaku_index: 0,
            danmaku_fallback: String::new(),
            danmaku_pending: None,
            danmaku_search: None,
            danmaku_search_key: None,
            danmaku_search_page: None,
            danmaku_manual: None,
            danmaku_stream: None,
            danmaku_on: prefs.danmaku,
            skip_segments: Vec::new(),
            skip_opening: pholix_playback::skip::TIME_UNSET,
            skip_ending: pholix_playback::skip::TIME_UNSET,
            history_scale: None,
            rev_sort: false,
            rev_play: false,
            live_line: 0,
            result_position_ms: 0,
            playback_failed: false,
            repeat_one: false,
            fallback_stage: None,
            fallback_hits: Vec::new(),
            fallback_failed: std::collections::BTreeSet::new(),
            fallback_resume_ms: 0,
            fallback_keyword: String::new(),
            fallback_episode: String::new(),
            tick: 0.0,
            wake: Wake::default(),
            media: None,
            preloader: pholix_playback::preload::Preloader::new(),
            preload_epoch: 0,
            preload_target: None,
            preload_job: None,
            history_db: LocalDb::open(),
            history_state: None,
            favorites_state: None,
            search: None,
            search_words_rx: None,
            search_word_query: None,
            settings: SettingsState::new(prefs),
            audio_effect: pholix_feature_settings::audio::AudioEffectPanel::new(),
            voice: VoiceSubtitle::new(),
            plugins: None,
            keys: None,
            subtitle_services: None,
            translation_services: None,
            translation_edit: None,
            chatgpt_account: load_chatgpt_account(),
            chatgpt_page: None,
            chatgpt_rx: None,
            #[cfg(not(target_arch = "wasm32"))]
            chatgpt_cancel: None,
            pending_external_url: None,
            translation_models_rx: None,
            translation_models_source: None,
            translation_models_cache: Vec::new(),
            translation_probe_rx: None,
            translation_sort_rx: None,
            translation_sort_pending: 0,
            translation_sort_timings: Vec::new(),
            text_edit: None,
            history_key: String::new(),
            episode_url: String::new(),
            history_at: 0.0,
            drag_axis: None,
            drag_start_time: 0.0,
            drag_start_volume: 1.0,
            seek_preview: None,
            scrub_preview: None,
            cast: CastState::default(),
            cast_rx: None,
            cast_poll: None,
            #[cfg(not(target_arch = "wasm32"))]
            cast_proxy: None,
            media_headers: std::collections::BTreeMap::new(),
            #[cfg(not(target_arch = "wasm32"))]
            dlna_receive: None,
            #[cfg(not(target_arch = "wasm32"))]
            remote: None,
            #[cfg(not(target_arch = "wasm32"))]
            remote_rx: None,
            #[cfg(not(target_arch = "wasm32"))]
            remote_actions: None,
            #[cfg(not(target_arch = "wasm32"))]
            sync_send: None,
            #[cfg(not(target_arch = "wasm32"))]
            remote_status: Arc::new(Mutex::new(pholix_remote::Status::default())),
            web: None,
            web_back: Screen::Home,
            web_rx,
            #[cfg(not(target_arch = "wasm32"))]
            web_tx,
            spider_rx,
            #[cfg(not(target_arch = "wasm32"))]
            spider_tx,
            dialog: None,
            dialog_queue: std::collections::VecDeque::new(),
            dialog_rx,
            #[cfg(not(target_arch = "wasm32"))]
            dialog_tx,
            update: UpdateState::default(),
            update_back: Screen::Home,
        };
        state.sync_remote();
        state.apply_boot_live();
        #[cfg(not(target_arch = "wasm32"))]
        if !cfg!(test) && state.settings.settings().update {
            state.check_update(false);
        }
        state
    }
    /// 启动进入直播（TV `ConfigEvent.boot`）：全局设置或当前直播源的 `boot` 为真。
    pub(crate) fn apply_boot_live(&mut self) -> bool {
        let boot = self.settings.settings().boot_live
            || self
                .live_sources
                .get(self.live_source)
                .is_some_and(|live| live.boot);
        if boot && self.live.is_some() {
            self.open_live()
        } else {
            false
        }
    }
    /// 追加一条按时间顺序的日志，超出容量丢弃最旧项。
    pub(crate) fn push_log(&mut self, line: impl Into<String>) {
        if self.logs.len() >= LOG_CAPACITY {
            self.logs.pop_front();
        }
        self.logs.push_back(line.into());
    }
    /// 设置用户可见错误，同时写一条日志，供遥控页回看。
    pub(crate) fn set_error(&mut self, message: impl Into<String>) {
        let message = message.into();
        self.push_log(pholix_ui::tf!("log.error", ("message", &message)));
        self.error = Some(message);
    }
    /// Depot 结果落地；`Vod` 直接进首页，`Depot` 则替换候选列表。
    pub(crate) fn apply_config_document(&mut self, document: ConfigDocument) -> bool {
        match document {
            ConfigDocument::Vod(config) => {
                self.adopt_config(*config);
                true
            }
            ConfigDocument::Depot(entries) => {
                let Some(depot) = self.depot.as_mut() else {
                    return false;
                };
                depot.entries = entries;
                depot.cursor = 0;
                depot.error = None;
                true
            }
        }
    }
    pub(crate) fn adopt_config(&mut self, config: VodConfig) {
        catalog::configure(&config);
        self.remember_config(&config);
        self.settings.set_config_service(&config.service);
        self.parses = config.parses;
        self.config_flags = config.flags;
        self.config_danmaku = config.danmaku;
        self.home = HomeState::new(config.sites);
        self.home.set_notice(&config.notice);
        self.home.set_config_error(None);
        self.refresh_home_history();
        self.home_menu = None;
        self.queue_wall(&config.wallpaper);
        self.queue_logo(&config.logo);
        self.depot = None;
        self.current_site = None;
        self.current_category = None;
        self.screen = Screen::Home;
        self.error = None;
    }
    /// 把当前配置写入 `Config` 表，整库备份才有可校验的配置。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn remember_config(&self, config: &VodConfig) {
        let Some(db) = self.history_db.0.as_ref() else {
            return;
        };
        let Ok(json) = serde_json::to_string(config) else {
            return;
        };
        if json.is_empty() {
            return;
        }
        let url = self.settings.settings().config_url;
        let _ = db.save_config(&pholix_store::model::ConfigRecord {
            time: now_millis(),
            url: (!url.is_empty()).then_some(url),
            json: Some(json),
            name: Some(pholix_ui::t!("config.current").to_owned()),
            ..pholix_store::model::ConfigRecord::default()
        });
    }
    pub(crate) fn poll_depot(&mut self) -> bool {
        let Some(depot) = self.depot.as_mut() else {
            return false;
        };
        let Some(rx) = depot.pending.take() else {
            return false;
        };
        match rx.try_recv() {
            Ok(Ok(document)) => {
                let selected = self
                    .depot
                    .as_ref()
                    .and_then(|depot| depot.entries.get(depot.cursor))
                    .map(|entry| entry.url.clone());
                if let Some(url) = selected {
                    self.settings.set_config_url(url);
                    save_settings(self.settings.settings());
                }
                self.apply_config_document(document)
            }
            Ok(Err(message)) => {
                if let Some(depot) = self.depot.as_mut() {
                    depot.error = Some(message);
                }
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                if let Some(depot) = self.depot.as_mut() {
                    depot.pending = Some(rx);
                }
                false
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                if let Some(depot) = self.depot.as_mut() {
                    depot.error = Some(pholix_ui::t!("config.thread_exited").to_owned());
                }
                true
            }
        }
    }
    pub(crate) fn home_down(&mut self) -> bool {
        match self.home_menu {
            Some(index) if index + 1 < 5 => {
                self.home_menu = Some(index + 1);
                true
            }
            Some(_) => {
                self.home_menu = None;
                true
            }
            None => self.home.move_down(),
        }
    }
    pub(crate) fn home_up(&mut self) -> bool {
        match self.home_menu {
            Some(0) => false,
            Some(index) => {
                self.home_menu = Some(index - 1);
                true
            }
            None if self.home.cursor().index() == 0 => {
                self.home_menu = Some(4);
                true
            }
            None => self.home.move_up(),
        }
    }
    /// 首页动作条：`0` 直播、`1` 历史、`2` 搜索、`3` 收藏、`4` 设置。
    pub(crate) fn open_home_menu(&mut self, index: usize) -> bool {
        self.home_menu = None;
        match index {
            0 => self.open_live(),
            1 => self.open_history(),
            2 => self.open_search(),
            3 => self.open_favorites(),
            4 => self.open_settings(),
            _ => false,
        }
    }
    pub(crate) fn open_selected_site(&mut self) -> bool {
        self.home_menu = None;
        let Some(site) = self.home.selected().cloned() else {
            return false;
        };
        self.current_site = Some(site.clone());
        self.browse = BrowseState::default();
        self.error = None;
        self.screen = Screen::Browse;
        self.pending = catalog::home(site, self.wake.0.clone());
        true
    }
    pub(crate) fn open_selected_category(&mut self) -> bool {
        let (Some(site), Some(category)) =
            (self.current_site.clone(), self.current_category.clone())
        else {
            return false;
        };
        let extend = if site.kind == Some(1) || site.kind == Some(4) {
            self.browse.extend()
        } else {
            std::collections::BTreeMap::new()
        };
        self.list = None;
        self.error = None;
        self.screen = Screen::List;
        self.list_page = 1;
        self.list_pages = 0;
        self.list_append = false;
        self.pending = catalog::category(
            site,
            category.type_id,
            extend,
            "1".to_owned(),
            self.wake.0.clone(),
        );
        true
    }
    /// 列表页下一页；无更多、请求在途或不在列表页时返回 `false`。
    pub(crate) fn load_more(&mut self) -> bool {
        if self.screen != Screen::List
            || self.list_append
            || self.pending.is_some()
            || !self.list.as_ref().is_some_and(ListState::has_more)
        {
            return false;
        }
        let (Some(site), Some(category)) =
            (self.current_site.clone(), self.current_category.clone())
        else {
            return false;
        };
        let page = self.list_page + 1;
        self.pending = catalog::category(
            site,
            category.type_id,
            self.browse.extend(),
            page.to_string(),
            self.wake.0.clone(),
        );
        if self.pending.is_none() {
            return false;
        }
        self.list_page = page;
        self.list_append = true;
        true
    }
    pub(crate) fn open_selected_vod(&mut self) -> bool {
        let Some(site) = self.current_site.clone() else {
            return false;
        };
        let Some(id) = self
            .list
            .as_ref()
            .and_then(|list| list.selected())
            .map(|vod| vod.vod_id.clone())
        else {
            return false;
        };
        self.detail = None;
        self.reset_covers();
        self.error = None;
        self.screen = Screen::Detail;
        self.pending = catalog::detail(site, id, self.wake.0.clone());
        true
    }
    pub(crate) fn back(&mut self) -> bool {
        if self.error.take().is_some() {
            return true;
        }
        if self.screen == Screen::Settings && self.plugins.take().is_some() {
            return true;
        }
        if matches!(self.screen, Screen::Settings | Screen::DanmakuSearch)
            && self.text_edit.take().is_some()
        {
            return true;
        }
        if self.screen == Screen::Home && self.depot.take().is_some() {
            return true;
        }
        if self.screen == Screen::Home && self.home_menu.take().is_some() {
            return true;
        }
        match self.screen {
            Screen::Home
            | Screen::Web
            | Screen::Dialog
            | Screen::Player
            | Screen::DanmakuSearch
            | Screen::Update => self.back_leave(),
            Screen::Picker
            | Screen::Keys
            | Screen::SubtitleServices
            | Screen::TranslationServiceEdit
            | Screen::ChatGptAccount
            | Screen::TranslationServices => self.back_overlay(),
            _ => self.back_page(),
        }
    }
    /// 普通页面的上一层：只改屏幕。
    pub(crate) fn back_page(&mut self) -> bool {
        self.screen = match self.screen {
            Screen::Browse => Screen::Home,
            Screen::List => Screen::Browse,
            Screen::Detail => Screen::List,
            Screen::Cast => Screen::Settings,
            Screen::Epg => Screen::Live,
            Screen::AudioEffect | Screen::VoiceSubtitle => Screen::Player,
            _ => Screen::Home,
        };
        if self.screen == Screen::Home {
            self.refresh_home_history();
        }
        true
    }
    /// 浮层页面：清掉浮层状态再回到宿主屏幕。
    pub(crate) fn back_overlay(&mut self) -> bool {
        match self.screen {
            Screen::Picker => {
                self.picker = None;
                self.screen = Screen::Player;
            }
            Screen::Keys => {
                self.keys = None;
                self.screen = Screen::Settings;
            }
            Screen::SubtitleServices => {
                self.subtitle_services = None;
                self.screen = Screen::Settings;
            }
            Screen::TranslationServiceEdit => {
                self.translation_edit = None;
                self.translation_probe_rx = None;
                self.screen = Screen::TranslationServices;
            }
            Screen::ChatGptAccount => {
                self.cancel_chatgpt_sign_in();
                self.chatgpt_page = None;
                self.screen = Screen::TranslationServices;
            }
            _ => {
                self.translation_services = None;
                self.translation_sort_rx = None;
                self.translation_sort_pending = 0;
                self.translation_sort_timings.clear();
                self.screen = Screen::Settings;
            }
        }
        true
    }
    /// 有额外收尾的页面：网页、弹窗、播放、搜索弹幕、更新。
    pub(crate) fn back_leave(&mut self) -> bool {
        match self.screen {
            Screen::Home => false,
            Screen::Web => self.close_web(),
            Screen::Update => self.close_update(),
            Screen::Dialog => {
                if let Some(dialog) = self.dialog.as_mut() {
                    if !dialog.cancelable {
                        return false;
                    }
                    dialog.cancel();
                }
                self.finish_dialog();
                true
            }
            Screen::DanmakuSearch => {
                self.danmaku_search_page = None;
                self.danmaku_manual = None;
                self.screen = Screen::Player;
                true
            }
            _ => {
                self.clear_preload();
                self.cancel_translation_task();
                if let Some(clip) = self.media.take() {
                    clip.pause();
                }
                self.screen = self.player_back;
                if self.screen == Screen::Home {
                    self.refresh_home_history();
                }
                true
            }
        }
    }
    /// 后台任务完成；返回状态是否变化。
    pub(crate) fn apply_loaded(&mut self, loaded: Loaded) -> bool {
        self.pending = None;
        match loaded {
            Loaded::Page(page) => self.apply_loaded_page(*page),
            Loaded::Detail { vod, danmaku } => self.apply_loaded_detail(vod, danmaku),
            Loaded::Play(play) => self.apply_loaded_play(*play),
            Loaded::Parsed { url, header } => {
                if self.screen != Screen::Player {
                    return false;
                }
                self.start_player(&url, &header, false);
                true
            }
            Loaded::Search(hits) => {
                let Some(search) = self.search.as_mut() else {
                    return false;
                };
                search.set_hits(
                    hits.into_iter()
                        .map(|hit| pholix_feature_search::SearchHit {
                            site: hit.site,
                            vod: hit.vod,
                        })
                        .collect(),
                );
                self.screen == Screen::Search
            }
            Loaded::Failed(message) => {
                if let Some(search) = self.search.as_mut() {
                    search.set_loading(false);
                }
                if self.list_append {
                    self.list_append = false;
                    self.list_page = self.list_page.saturating_sub(1).max(1);
                }
                self.set_error(message);
                true
            }
        }
    }
    /// 首页/分类载荷：分类页换整页，列表页按追加标记合并或新建。
    pub(crate) fn apply_loaded_page(&mut self, page: VodResult) -> bool {
        match self.screen {
            Screen::Browse => {
                let Some(site) = self.current_site.clone() else {
                    return false;
                };
                self.browse = BrowseState::with_categories(site.name.clone(), page.categories);
                true
            }
            Screen::List => {
                self.list_pages = page.pagecount.unwrap_or(0);
                if self.list_append {
                    self.append_list_page(page);
                } else {
                    self.open_list_page(page);
                }
                true
            }
            _ => false,
        }
    }
    /// 翻页追加：空页时回退缩页数，保留已有列表。
    pub(crate) fn append_list_page(&mut self, page: VodResult) {
        self.list_append = false;
        if page.list.is_empty() {
            self.list_pages = i64::from(self.list_page);
        }
        let from = self.list.as_ref().map_or(0, |list| list.items().len());
        if let Some(list) = self.list.as_mut() {
            list.append(page.list);
            list.set_pages(self.list_page, self.list_pages);
        } else {
            let title = self
                .current_category
                .as_ref()
                .map_or_else(String::new, |category| category.type_name.clone());
            let mut list = ListState::new(title, page.list);
            list.set_pages(self.list_page, self.list_pages);
            self.list = Some(list);
        }
        self.queue_list_covers(from);
    }
    /// 换页：新建列表并重排封面。
    pub(crate) fn open_list_page(&mut self, page: VodResult) {
        let title = self
            .current_category
            .as_ref()
            .map_or_else(String::new, |category| category.type_name.clone());
        let mut list = ListState::new(title, page.list);
        list.set_pages(self.list_page, self.list_pages);
        self.list = Some(list);
        self.reset_covers();
        self.queue_list_covers(0);
    }
    /// 详情载荷：带收藏与倒序偏好建页，并排详情封面。
    pub(crate) fn apply_loaded_detail(
        &mut self,
        vod: Box<pholix_core::model::Vod>,
        danmaku: Vec<Danmaku>,
    ) -> bool {
        if self.screen != Screen::Detail {
            return false;
        }
        self.set_danmaku_sources(danmaku);
        let pic = vod.vod_pic.clone();
        let headers = self
            .current_site
            .as_ref()
            .map(|site| site.header.clone())
            .unwrap_or_default();
        let mut detail = DetailState::new(*vod);
        self.rev_sort = false;
        self.rev_play = false;
        if let Some(site) = self.current_site.as_ref() {
            let key = pholix_core::browse::history_key(&site.key, &detail.vod().vod_id, 0);
            detail.set_favorite(self.history_db.is_favorite(&key));
            if let Some(record) = self.history_db.load(&key) {
                self.rev_sort = record.rev_sort;
                self.rev_play = record.rev_play;
                if record.rev_sort {
                    detail.reverse_episodes();
                }
            }
        }
        self.detail = Some(detail);
        self.reset_covers();
        self.enqueue_cover(CoverSlot::Detail, &pic, &headers);
        true
    }
    /// 播放载荷：先取地址，再按需走解析，最后起播。
    pub(crate) fn apply_loaded_play(&mut self, play: VodResult) -> bool {
        if self.screen != Screen::Player {
            return false;
        }
        let Some(source) = play_source(&play) else {
            self.set_error(pholix_ui::t!("player.empty_url"));
            return true;
        };
        if needs_parse(&play, &self.config_flags) {
            self.start_parse_or_web(&source, &play);
            return true;
        }
        self.apply_play_metadata(&play);
        self.start_player(&source, &play.header, true);
        true
    }
    /// 需要解析的播放载荷：type 1 走 JSON 服务，其余交给系统 WebView 解析页。
    pub(crate) fn start_parse_or_web(&mut self, source: &str, play: &VodResult) {
        // 解析服务只替换播放地址；位置、跳过段、弹幕与元数据仍来自播放载荷。
        self.apply_play_metadata(play);
        let parse = self
            .parses
            .iter()
            .find(|parse| {
                parse.kind == Some(1) && (play.jx_from.is_empty() || parse.name == play.jx_from)
            })
            .or_else(|| self.parses.iter().find(|parse| parse.kind == Some(1)))
            .cloned();
        if let Some(parse) = parse {
            self.pending = catalog::parse_json(
                parse,
                source.to_owned(),
                play.header.clone(),
                self.wake.0.clone(),
            );
            return;
        }
        let Some(jxs) = web_jxs(&self.parses, &play.jx_from) else {
            self.set_error(pholix_ui::t!("config.no_parse"));
            return;
        };
        self.start_web_parse(&jxs, source, play);
    }
    pub(crate) fn selected_category(&mut self) {
        self.current_category = self.browse.selected().cloned();
    }
}
