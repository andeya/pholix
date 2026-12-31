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
        let mut state = Self {
            screen: Screen::Home,
            home,
            me: MeState::default(),
            // 电视首屏把焦点放在顶部入口条（搜索/直播/我的），避免选中的海报落在首屏折线以下。
            home_menu: pholix_ui::responsive::uses_leanback_nav().then_some(0),
            home_clock_min: 0,
            started_at: std::time::Instant::now(),
            play_started_at: None,
            first_play_ms: None,
            playback_clock: 0.0,
            default_source: None,
            default_source_base: None,
            home_shelves: Vec::new(),
            home_categories: Vec::new(),
            category_feed: None,
            home_feed: None,
            detail_back: Screen::Home,
            browse_back: Screen::Home,
            detail_autoplay: false,
            list_back: Screen::Browse,
            sources_back: Screen::Me,
            depot: None,
            parses: Vec::new(),
            web_parse: None,
            web_parse_header: std::collections::BTreeMap::new(),
            #[cfg(any(
                target_os = "macos",
                target_os = "windows",
                target_os = "linux",
                target_os = "ios",
                target_os = "android"
            ))]
            web_parse_probe: None,
            config_flags: Vec::new(),
            config_danmaku: String::new(),
            browse: BrowseState::default(),
            browse_site_cursor: None,
            list: None,
            detail: None,
            player_volume_open: false,
            player_fullscreen: false,
            player_locked: false,
            player_in_pip: false,
            player_brightness: 1.0,
            player_brightness_overridden: false,
            player_favorite: false,
            player_speed_hold: None,
            player_rotation: 0,
            player_landscape: None,
            player_dock_hover: false,
            detail_sources: Vec::new(),
            detail_sources_pending: None,
            picker: None,
            cover_epoch: 0,
            cover_queue: std::collections::VecDeque::new(),
            cover_pending: Vec::new(),
            live: None,
            live_pending: None,
            live_loading: false,
            live_error: None,
            live_sources: Vec::new(),
            live_source: 0,
            current_site: None,
            current_category: None,
            source_directory: Vec::new(),
            pending: None,
            retry_action: None,
            list_page: 1,
            list_pages: 0,
            list_append: false,
            taps: pholix_ui::Taps::new(),
            brand_icon: None,
            error: None,
            logs: std::collections::VecDeque::new(),
            player_title: String::new(),
            player_artist: String::new(),
            player_episode_label: String::new(),
            player_artwork: String::new(),
            player_from_live: false,
            live_wait_started: 0,
            player_more: false,
            player_info: false,
            player_sleep_minutes: None,
            player_sleep_at: None,
            player_sleep_remaining: None,
            player_notice: None,
            cast_back: Screen::Settings,
            player_subtitle_style: false,
            player_danmaku_style: false,
            player_skip_sheet: false,
            skip_opening_input: TextEdit::default(),
            skip_ending_input: TextEdit::default(),
            player_skip_error: None,
            silence_gaps: Vec::new(),
            silence_scan_url: String::new(),
            silence_pending: None,
            player_remote_menu: None,
            sniff_pending: None,
            sniff_resume: None,
            player_controls_visible: true,
            player_controls_manually_hidden: false,
            player_controls_at: -1.0,
            now_playing: None,
            now_playing_at: 0.0,
            #[cfg(not(target_arch = "wasm32"))]
            pcm: None,
            #[cfg(not(target_arch = "wasm32"))]
            pcm_source: None,
            #[cfg(not(target_arch = "wasm32"))]
            pcm_failed: String::new(),
            #[cfg(not(target_arch = "wasm32"))]
            pcm_muted: false,
            #[cfg(not(target_arch = "wasm32"))]
            pcm_volume: 1.0,
            #[cfg(not(target_arch = "wasm32"))]
            pcm_output_playing: false,
            #[cfg(not(target_arch = "wasm32"))]
            pcm_auto: !cfg!(test),
            #[cfg(not(target_arch = "wasm32"))]
            session_artwork: None,
            #[cfg(not(target_arch = "wasm32"))]
            session_artwork_pending: None,
            #[cfg(not(target_arch = "wasm32"))]
            session_artwork_miss: String::new(),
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
            pending_data_transfer: None,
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
            play_mode: PlayMode::Auto,
            fallback_stage: None,
            fallback_hits: Vec::new(),
            fallback_failed: std::collections::BTreeSet::new(),
            fallback_exhausted: false,
            fallback_resume_ms: 0,
            fallback_keyword: String::new(),
            fallback_episode: String::new(),
            tick: 0.0,
            wake: Wake::default(),
            media: None,
            media_playback: None,
            media_probe: false,
            preloader: pholix_playback::preload::Preloader::new(),
            preload_epoch: 0,
            preload_target: None,
            preload_job: None,
            history_db: LocalDb::open(),
            history_state: None,
            favorites_state: None,
            search: None,
            search_stream: None,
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
            drag_start_brightness: 1.0,
            drag_level_brightness: 0.5,
            drag_level_volume: 0.5,
            system_volume: 1.0,
            playback_notice: None,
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
    /// 启动进入直播：全局设置或当前直播源的 `boot` 为真。
    pub(crate) fn apply_boot_live(&mut self) -> bool {
        let boot = self.settings.settings().boot_live
            || self
                .live_sources
                .get(self.live_source)
                .is_some_and(|live| live.boot);
        if boot && (self.live.is_some() || self.settings.settings().boot_live) {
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
    /// 设置当前请求与可重试上下文；`receiver` 为空时不覆盖重试上下文。
    pub(crate) fn set_request(
        &mut self,
        receiver: Option<Receiver<Loaded>>,
        retry: RetryAction,
    ) -> bool {
        self.pending = receiver;
        if self.pending.is_some() {
            self.retry_action = Some(retry);
            true
        } else {
            false
        }
    }
    /// 离开页面或返回时丢弃在途请求，旧响应不会再落进新页面。
    pub(crate) fn cancel_request(&mut self) {
        self.pending = None;
        self.retry_action = None;
    }
    /// 错误页「重试」：按失败前的请求上下文重新发一次，不改变当前片源/分类/剧集。
    pub(crate) fn retry_failed(&mut self) -> bool {
        let Some(action) = self.retry_action.clone() else {
            return false;
        };
        self.error = None;
        match action {
            RetryAction::Home(site) => {
                self.current_site = Some(site.clone());
                self.browse = BrowseState::default();
                self.screen = Screen::Browse;
                let retry = RetryAction::Home(site.clone());
                self.set_request(catalog::home(site, self.wake.0.clone()), retry)
            }
            RetryAction::Category {
                site,
                type_id,
                extend,
                page,
                append,
            } => {
                let on_home_tab = self.screen == Screen::Home && self.home.active_tab() > 0;
                self.current_site = Some(site.clone());
                if !on_home_tab {
                    self.screen = Screen::List;
                }
                if append {
                    if let Ok(number) = page.parse::<u32>() {
                        self.list_page = number;
                    }
                    self.list_append = true;
                } else {
                    self.list = None;
                    self.list_page = 1;
                    self.list_pages = 0;
                    self.list_append = false;
                }
                let retry = RetryAction::Category {
                    site: site.clone(),
                    type_id: type_id.clone(),
                    extend: extend.clone(),
                    page: page.clone(),
                    append,
                };
                self.set_request(
                    catalog::category(site, type_id, extend, page, self.wake.0.clone()),
                    retry,
                )
            }
            RetryAction::CategoryFeed { append } => {
                if self.category_feed.is_none() {
                    return self.load_home_category();
                }
                self.request_category_feed(append)
            }
            RetryAction::Detail { site, id } => {
                self.current_site = Some(site.clone());
                self.screen = Screen::Detail;
                let retry = RetryAction::Detail {
                    site: site.clone(),
                    id: id.clone(),
                };
                self.set_request(catalog::detail(site, id, self.wake.0.clone()), retry)
            }
            RetryAction::Player { site, flag, id } => {
                self.current_site = Some(site.clone());
                self.screen = Screen::Player;
                let retry = RetryAction::Player {
                    site: site.clone(),
                    flag: flag.clone(),
                    id: id.clone(),
                };
                self.set_request(catalog::player(site, flag, id, None), retry)
            }
            RetryAction::Parse { parse, url, header } => {
                let retry = RetryAction::Parse {
                    parse: parse.clone(),
                    url: url.clone(),
                    header: header.clone(),
                };
                self.set_request(
                    catalog::parse_json(parse, url, header, self.wake.0.clone()),
                    retry,
                )
            }
        }
    }
    /// 记录当前片源最近一次请求是否可达，供「管理片源」显示。
    pub(crate) fn mark_site_health(&mut self, available: bool) {
        let Some(key) = self
            .current_site
            .as_ref()
            .map(|site| site.key.clone())
            .filter(|key| !key.is_empty())
        else {
            return;
        };
        let mut settings = self.settings.settings().clone();
        if settings.site_health.get(&key) == Some(&available) {
            return;
        }
        settings.site_health.insert(key, available);
        self.settings.replace_settings(settings.clone());
        save_settings(settings);
    }
    /// 设置用户可见错误，同时写一条日志，供遥控页回看。
    pub(crate) fn set_error(&mut self, message: impl Into<String>) {
        let message = message.into();
        self.push_log(pholix_ui::tf!("log.error", ("message", &message)));
        self.error = Some(friendly_error(&message));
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
        let base = config_base_url(&self.settings.settings().config_url)
            .or_else(|| self.default_source_base.clone());
        let (sites, skipped) = filter_supported_sites(config.sites, base.as_deref());
        let disabled = self.settings.settings().disabled_sites.clone();
        self.source_directory = sites.clone();
        let active: Vec<Site> = sites
            .into_iter()
            .filter(|site| !disabled.contains(&site.key))
            .collect();
        let mut home = HomeState::new(active);
        home.set_total_sites(self.source_directory.len());
        home.set_config_error(None);
        home.set_skipped_sites(skipped.total);
        home.set_skipped_breakdown(skipped.java, skipped.node);
        if home.sites().is_empty() && self.source_directory.is_empty() && skipped.total > 0 {
            home.set_config_error(Some(pholix_ui::tf!(
                "home.unsupported_sites",
                ("count", &skipped.total)
            )));
        }
        self.home = home;
        // 配置重载会换掉 HomeState；页头品牌图标要跟着补回，不能被新对象清掉。
        if let Some(brand) = self.brand_icon.clone() {
            self.home.set_logo(brand);
        }
        self.live_sources.clear();
        self.live = None;
        self.live_source = 0;
        self.live_pending = None;
        self.live_loading = false;
        self.live_error = None;
        self.epg.clear();
        self.epg_pending = None;
        self.refresh_home_history();
        self.home_menu = None;
        self.queue_wall(&config.wallpaper);
        // 页头 logo 用 Pholix 自己的品牌图标（在 setup 里灌入）；不展示第三方配置里的站点头像。
        self.depot = None;
        self.current_site = None;
        self.current_category = None;
        self.detail_back = Screen::Home;
        self.browse_back = Screen::Home;
        self.list_back = Screen::Browse;
        self.screen = Screen::Home;
        self.error = None;
        self.start_home_feed();
    }
    /// 后台拉取内置推荐源；首帧显示加载态，成功后走正常的配置接入路径。
    pub(crate) fn start_default_source(&mut self) -> bool {
        if self.default_source.is_some() {
            return false;
        }
        let Some(rx) = fetch_default_config(self.wake.0.clone()) else {
            self.home.set_source_loading(false);
            return false;
        };
        self.default_source = Some(rx);
        self.home.set_source_loading(true);
        self.home.set_config_error(None);
        true
    }
    /// 内置推荐源的结果回流。
    pub(crate) fn poll_default_source(&mut self) -> bool {
        let Some(rx) = self.default_source.take() else {
            return false;
        };
        match rx.try_recv() {
            Ok(Ok(source)) => {
                self.home.set_source_loading(false);
                self.default_source_base = Some(source.url);
                self.adopt_config(source.config);
                true
            }
            Ok(Err(message)) => {
                self.home.set_source_loading(false);
                self.home.set_config_error(Some(message));
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.default_source = Some(rx);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.home.set_source_loading(false);
                self.home
                    .set_config_error(Some(pholix_ui::t!("home.default_source_empty").to_owned()));
                true
            }
        }
    }
    /// 重拉首页推荐货架与分类标签：清掉旧货架、旧标签与封面，后台按站点流式刷新。
    pub(crate) fn start_home_feed(&mut self) -> bool {
        self.home_feed = None;
        self.home_shelves.clear();
        self.home_categories.clear();
        self.category_feed = None;
        self.home.set_shelves(Vec::new());
        self.home.set_categories(Vec::new());
        self.home.set_tab_focus(false);
        if self.screen == Screen::Home {
            self.cancel_request();
            self.list = None;
            self.reset_covers();
        }
        self.home.set_feed_loading(false);
        let sites = self.home.sites().to_vec();
        let Some(rx) = catalog::home_feed(sites, self.wake.0.clone()) else {
            return false;
        };
        self.home_feed = Some(rx);
        self.home.set_feed_loading(true);
        true
    }
    /// 首页推荐货架与分类标签的结果回流：每次站点到达即刷新货架、标签与海报封面。
    pub(crate) fn poll_home_feed(&mut self) -> bool {
        let Some(rx) = self.home_feed.take() else {
            return false;
        };
        match rx.try_recv() {
            Ok(event) => {
                self.home_shelves = event.shelves;
                self.home_categories = event.categories;
                self.home.set_categories(
                    self.home_categories
                        .iter()
                        .map(|category| category.name.clone())
                        .collect(),
                );
                // 当前正停在分类标签上：晚到的站点补进正在看的聚合器，下次加载更多就能轮到它们。
                if self.screen == Screen::Home
                    && let Some(index) = self.home.active_tab().checked_sub(1)
                    && let Some(entry) = self.home_categories.get(index)
                    && let Some(feed) = self.category_feed.as_mut()
                {
                    let sources: Vec<catalog::CategorySource> = entry
                        .sources
                        .iter()
                        .map(|source| {
                            catalog::CategorySource::from_category(
                                source.site.clone(),
                                &source.category,
                            )
                        })
                        .collect();
                    let added = feed.add_sources(sources);
                    if added > 0 && self.pending.is_none() && self.list.is_some() {
                        let has_more = feed.has_more();
                        if let Some(list) = self.list.as_mut() {
                            list.set_has_more(has_more);
                        }
                    }
                }
                let previews: Vec<ShelfPreview> = self
                    .home_shelves
                    .iter()
                    .map(|shelf| ShelfPreview {
                        title: shelf.title.clone(),
                        items: shelf
                            .items
                            .iter()
                            .map(|item| PosterPreview {
                                name: item.vod.vod_name.clone(),
                                remark: item.vod.vod_remarks.clone(),
                                year: item.vod.vod_year.clone(),
                            })
                            .collect(),
                    })
                    .collect();
                self.home.set_shelves(previews);
                self.sync_card_favorites();
                self.queue_home_shelf_covers();
                // 当前选中的分类在新一批标签里不存在了：回到推荐并丢弃在途的分类请求。
                if self.screen == Screen::Home && self.home.active_tab() == 0 {
                    if matches!(self.retry_action, Some(RetryAction::Category { .. })) {
                        self.cancel_request();
                    }
                    if self.list.is_some() {
                        self.list = None;
                        self.reset_covers();
                    }
                }
                self.home_feed = Some(rx);
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.home_feed = Some(rx);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.home.set_feed_loading(false);
                true
            }
        }
    }
    /// 首页货架海报封面入队；先丢弃旧的货架封面任务与在途结果，已加载的槽位不重复下载。
    pub(crate) fn queue_home_shelf_covers(&mut self) {
        self.cover_queue
            .retain(|job| !matches!(job.slot, CoverSlot::HomeShelf(_)));
        self.cover_pending
            .retain(|(_, slot, _)| !matches!(slot, CoverSlot::HomeShelf(_)));
        let mut flat = 0;
        let mut jobs: Vec<(usize, String, std::collections::BTreeMap<String, String>)> = Vec::new();
        for (shelf_index, shelf) in self.home_shelves.iter().enumerate() {
            for (item_index, item) in shelf.items.iter().enumerate() {
                if !self.home.shelf_cover_loaded(shelf_index, item_index) {
                    jobs.push((flat, item.vod.vod_pic.clone(), item.site.header.clone()));
                }
                flat += 1;
            }
        }
        for (flat, pic, headers) in jobs {
            if !pic.trim().is_empty() {
                self.enqueue_cover(CoverSlot::HomeShelf(flat), &pic, &headers);
            }
        }
    }
    /// 点击首页分类标签：0 回推荐，其余切到对应分类并请求第一页。
    pub(crate) fn home_select_tab(&mut self, index: usize) -> bool {
        if index > self.home.categories().len() {
            return false;
        }
        if index == self.home.active_tab() {
            return self.home.set_tab_focus(false);
        }
        if !self.home.set_active_tab(index) {
            return false;
        }
        self.home.set_tab_focus(false);
        self.reload_home_tab()
    }
    /// 按当前标签重置内容区：推荐回到货架并补封面，分类请求第一页。
    fn reload_home_tab(&mut self) -> bool {
        self.cancel_request();
        self.error = None;
        self.list = None;
        self.category_feed = None;
        self.list_page = 1;
        self.list_pages = 0;
        self.list_append = false;
        self.reset_covers();
        if self.home.active_tab() == 0 {
            self.queue_home_shelf_covers();
            return true;
        }
        self.load_home_category()
    }
    /// 按当前分类标签建多来源聚合并请求第一轮；标签为推荐或没有对应分类时返回 `false`。
    pub(crate) fn load_home_category(&mut self) -> bool {
        let Some(entry) = self
            .home
            .active_tab()
            .checked_sub(1)
            .and_then(|index| self.home_categories.get(index))
            .cloned()
        else {
            return false;
        };
        let sources: Vec<catalog::CategorySource> = entry
            .sources
            .iter()
            .map(|source| {
                catalog::CategorySource::from_category(source.site.clone(), &source.category)
            })
            .collect();
        if sources.is_empty() {
            return false;
        }
        let feed = catalog::CategoryFeed::new(sources);
        if feed.source_count() == 0 {
            return false;
        }
        self.current_site = entry.sources.first().map(|source| source.site.clone());
        self.current_category = entry.sources.first().map(|source| source.category.clone());
        self.category_feed = Some(feed);
        self.request_category_feed(false)
    }
    /// 发一轮分类聚合请求：每个空缓冲且未耗尽的来源各取一页。
    fn request_category_feed(&mut self, append: bool) -> bool {
        let Some(feed) = self.category_feed.as_ref() else {
            return false;
        };
        let requests = feed.pending_requests();
        if requests.is_empty() {
            // 来源缓冲区里还有上一批溢出的条目：先就地轮询取片，不够再发下一页请求。
            if feed.has_more() {
                self.list_append = append;
                return self.apply_category_pages(Vec::new());
            }
            if let Some(list) = self.list.as_mut() {
                list.set_has_more(false);
            }
            self.list_append = false;
            return false;
        }
        let retry = RetryAction::CategoryFeed { append };
        if !self.set_request(
            catalog::category_pages(requests, self.wake.0.clone()),
            retry,
        ) {
            return false;
        }
        self.list_append = append;
        true
    }
    /// 标签条聚焦时左右移动并即时加载；焦点不在标签条返回 `false`。
    pub(crate) fn home_tab_move(&mut self, forward: bool) -> bool {
        if !self.home.move_tab(forward) {
            return false;
        }
        self.reload_home_tab()
    }
    /// 标签条上按 Enter：收起标签焦点；分类标签还没有内容时补一次请求。
    pub(crate) fn home_tab_activate(&mut self) -> bool {
        self.home.set_tab_focus(false);
        if self.home.active_tab() > 0 && self.list.is_none() && self.pending.is_none() {
            let _ = self.load_home_category();
        }
        true
    }
    /// 向上进入分类标签条；没有分类标签时返回 `false`。
    pub(crate) fn enter_home_tabs(&mut self) -> bool {
        self.home.set_tab_focus(true)
    }
    /// 首页分类标签内容为空时补拉一次（离开再回来、返回首页时用）。
    pub(crate) fn resume_home_tab(&mut self) {
        if self.home.active_tab() > 0 && self.list.is_none() && self.pending.is_none() {
            self.list_page = 1;
            self.list_pages = 0;
            self.list_append = false;
            let _ = self.load_home_category();
        }
    }
    /// 分类网格内的方向键移动：左右在同一行，上下隔一行（列数取当前断点）。
    fn home_category_move(&mut self, dx: isize, dy: isize) -> bool {
        let Some(list) = self.list.as_ref() else {
            return false;
        };
        let len = list.items().len() as isize;
        if len == 0 {
            return false;
        }
        let current = list.selected_index().unwrap_or(0) as isize;
        let columns = isize::try_from(pholix_ui::responsive::current_columns())
            .unwrap_or(1)
            .max(1);
        let target = if dx != 0 {
            let target = current + dx;
            if target < 0 || target >= len || target / columns != current / columns {
                return false;
            }
            target
        } else {
            let row = current / columns;
            let column = current % columns;
            let target = (row + dy) * columns + column;
            if target < 0 || target >= len {
                return false;
            }
            target
        };
        if target == current {
            return false;
        }
        self.list
            .as_mut()
            .is_some_and(|list| list.select(target as usize))
    }
    /// 打开首页第 `index` 张海报（扁平下标）：按片名直达详情，返回回到首页。
    pub(crate) fn open_home_poster(&mut self, index: usize) -> bool {
        self.detail_autoplay = false;
        let mut offset = 0;
        let mut item = None;
        for shelf in &self.home_shelves {
            if index < offset + shelf.items.len() {
                item = shelf.items.get(index - offset).cloned();
                break;
            }
            offset += shelf.items.len();
        }
        let Some(item) = item else {
            return false;
        };
        self.current_site = Some(item.site.clone());
        self.current_category = None;
        self.detail = None;
        self.detail_sources.clear();
        self.detail_sources_pending = None;
        self.detail_back = Screen::Home;
        self.reset_covers();
        self.error = None;
        self.screen = Screen::Detail;
        let retry = RetryAction::Detail {
            site: item.site.clone(),
            id: item.vod.vod_id.clone(),
        };
        self.set_request(
            catalog::detail(
                item.site.clone(),
                item.vod.vod_id.clone(),
                self.wake.0.clone(),
            ),
            retry,
        )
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
        let url = if url.trim().is_empty() {
            self.default_source_base.clone().unwrap_or_default()
        } else {
            url
        };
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
        if let Some(index) = self.home_menu {
            if index + 1 < pholix_feature_home::HOME_MENU_ITEMS {
                self.home_menu = Some(index + 1);
                return true;
            }
            self.home_menu = None;
            if self.home.tab_focus() {
                self.home.set_tab_focus(false);
                return true;
            }
            if self.enter_home_tabs() {
                return true;
            }
            return self.home.move_down();
        }
        if self.home.tab_focus() {
            self.home.set_tab_focus(false);
            return true;
        }
        if self.home.active_tab() == 0 {
            self.home.move_down()
        } else {
            self.home_category_move(0, 1)
        }
    }
    pub(crate) fn home_up(&mut self) -> bool {
        match self.home_menu {
            Some(0) => false,
            Some(index) => {
                self.home_menu = Some(index - 1);
                true
            }
            None => {
                if self.home.tab_focus() {
                    if pholix_ui::responsive::uses_leanback_nav() {
                        self.home_menu = Some(pholix_feature_home::HOME_MENU_ITEMS - 1);
                        return true;
                    }
                    return false;
                }
                let moved = if self.home.active_tab() == 0 {
                    self.home.move_up()
                } else {
                    self.home_category_move(0, -1)
                };
                if moved {
                    return true;
                }
                if self.enter_home_tabs() {
                    return true;
                }
                if pholix_ui::responsive::uses_leanback_nav() {
                    self.home_menu = Some(pholix_feature_home::HOME_MENU_ITEMS - 1);
                    return true;
                }
                false
            }
        }
    }
    /// 首页向左：菜单内左移，标签条内切标签，内容区上一张；已在最左返回 `false`。
    pub(crate) fn home_left(&mut self) -> bool {
        if let Some(index) = self.home_menu {
            if index > 0 {
                self.home_menu = Some(index - 1);
                return true;
            }
            return false;
        }
        if self.home.tab_focus() {
            return self.home_tab_move(false);
        }
        if self.home.active_tab() == 0 {
            self.home.move_left()
        } else {
            self.home_category_move(-1, 0)
        }
    }
    /// 首页向右：菜单内右移，标签条内切标签，内容区下一张；已在最右返回 `false`。
    pub(crate) fn home_right(&mut self) -> bool {
        if let Some(index) = self.home_menu {
            if index + 1 < pholix_feature_home::HOME_MENU_ITEMS {
                self.home_menu = Some(index + 1);
                return true;
            }
            return false;
        }
        if self.home.tab_focus() {
            return self.home_tab_move(true);
        }
        if self.home.active_tab() == 0 {
            self.home.move_right()
        } else {
            self.home_category_move(1, 0)
        }
    }
    /// 首页快捷导航：`0` 搜索、`1` 直播、`2` 我的。
    pub(crate) fn open_home_menu(&mut self, index: usize) -> bool {
        self.home_menu = None;
        match index {
            0 => self.open_search(),
            1 => self.open_live(),
            2 => self.open_me(),
            _ => false,
        }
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
        self.list_back = self.screen;
        self.screen = Screen::List;
        self.list_page = 1;
        self.list_pages = 0;
        self.list_append = false;
        let retry = RetryAction::Category {
            site: site.clone(),
            type_id: category.type_id.clone(),
            extend: extend.clone(),
            page: "1".to_owned(),
            append: false,
        };
        self.set_request(
            catalog::category(
                site,
                category.type_id,
                extend,
                "1".to_owned(),
                self.wake.0.clone(),
            ),
            retry,
        )
    }
    /// 列表页下一页；无更多、请求在途或不在列表页时返回 `false`。
    /// 首页分类标签走多来源聚合：从各来源缓冲轮询取片，不够再拉下一页。
    pub(crate) fn load_more(&mut self) -> bool {
        let home_tab = self.screen == Screen::Home && self.home.active_tab() > 0;
        if !(self.screen == Screen::List || home_tab)
            || self.list_append
            || self.pending.is_some()
            || !self.list.as_ref().is_some_and(ListState::has_more)
        {
            return false;
        }
        if home_tab {
            return self.request_category_feed(true);
        }
        let (Some(site), Some(category)) =
            (self.current_site.clone(), self.current_category.clone())
        else {
            return false;
        };
        let page = self.list_page + 1;
        let page_text = page.to_string();
        let extend = if home_tab {
            catalog::category_extend(&category)
        } else {
            self.browse.extend()
        };
        let retry = RetryAction::Category {
            site: site.clone(),
            type_id: category.type_id.clone(),
            extend: extend.clone(),
            page: page_text.clone(),
            append: true,
        };
        if !self.set_request(
            catalog::category(
                site,
                category.type_id,
                extend,
                page_text,
                self.wake.0.clone(),
            ),
            retry,
        ) {
            return false;
        }
        self.list_page = page;
        self.list_append = true;
        true
    }
    pub(crate) fn open_selected_vod(&mut self) -> bool {
        let Some(index) = self.list.as_ref().and_then(ListState::selected_index) else {
            return false;
        };
        self.open_vod_at(index)
    }
    /// 打开列表第 `index` 条（点击路径）：不改选中游标，避免先触发选区重绘/滚动。
    pub(crate) fn open_vod_at(&mut self, index: usize) -> bool {
        self.detail_autoplay = false;
        let origin = self
            .list
            .as_ref()
            .and_then(|list| list.origin(index))
            .cloned();
        let origin_site = origin.as_ref().map(|origin| origin.site.clone());
        let Some(site) = origin_site.or_else(|| self.current_site.clone()) else {
            return false;
        };
        let Some(id) = self
            .list
            .as_ref()
            .and_then(|list| list.items().get(index))
            .map(|vod| vod.vod_id.clone())
        else {
            return false;
        };
        // 聚合列表里每部影片可能来自不同站点：详情、封面与历史都用它自己的来源站点。
        self.current_site = Some(site.clone());
        self.detail = None;
        // 同一作品的其它来源：主来源详情先上屏，其它来源的线路随后并发补齐。
        self.detail_sources_pending = None;
        self.detail_sources = origin.map_or_else(Vec::new, |origin| {
            origin
                .refs
                .into_iter()
                .filter(|source| !(source.site.key == site.key && source.vod_id == id))
                .collect()
        });
        self.detail_back = if self.screen == Screen::Home {
            Screen::Home
        } else {
            Screen::List
        };
        self.reset_covers();
        self.error = None;
        self.screen = Screen::Detail;
        let retry = RetryAction::Detail {
            site: site.clone(),
            id: id.clone(),
        };
        self.set_request(catalog::detail(site, id, self.wake.0.clone()), retry)
    }
    pub(crate) fn back(&mut self) -> bool {
        // 播放页遥控菜单是播放页内的一层：返回先收起它，再谈退出播放或错误层。
        if self.screen == Screen::Player && self.close_player_remote_menu() {
            return true;
        }
        if self.error.take().is_some() {
            self.cancel_request();
            if self.screen == Screen::Player {
                // 播放页错误层在层内返回：回到进入播放前那一页（详情/首页/直播）。
                self.playback_failed = false;
                self.fallback_stage = None;
                return self.back_leave();
            }
            if self.screen == Screen::Home {
                if self.home.active_tab() > 0 {
                    // 首页分类请求失败后返回：回到推荐，不在错误标签上停留。
                    self.home.set_active_tab(0);
                    self.reload_home_tab();
                }
                return true;
            }
            // 其它页面的错误层只是覆盖在当前页上：清掉错误后按该页自己的返回规则离开
            // （详情/列表/分类/内容源回上一层，设置回上一级，浮层回到宿主页）。
        }
        // 叠在「更多设置」上的浮层是最上层：返回按栈顶到栈底依次收起，
        // 最后才收「更多设置」本身，再退出播放。
        if self.screen == Screen::Player && self.player_skip_sheet {
            self.player_skip_sheet = false;
            return true;
        }
        if self.screen == Screen::Player && self.player_danmaku_style {
            self.player_danmaku_style = false;
            return true;
        }
        if self.screen == Screen::Player && self.player_subtitle_style {
            self.player_subtitle_style = false;
            return true;
        }
        // 播放信息浮层同理：返回先收起。
        if self.screen == Screen::Player && self.player_info {
            self.player_info = false;
            return true;
        }
        // 展开的「更多设置」是播放页内的一层：返回先收起它，再退出播放。
        if self.screen == Screen::Player && self.player_more {
            self.player_more = false;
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
        if self.screen == Screen::Settings && self.settings.back_page() {
            return true;
        }
        if self.screen == Screen::Home && self.depot.take().is_some() {
            return true;
        }
        if self.screen == Screen::Home && self.home_menu.take().is_some() {
            return true;
        }
        // 首页分类标签是推荐页内的一层：返回先退出标签条，再回到推荐。
        if self.screen == Screen::Home
            && self.depot.is_none()
            && self.home_menu.is_none()
            && (self.home.tab_focus() || self.home.active_tab() > 0)
        {
            if self.home.tab_focus() {
                self.home.set_tab_focus(false);
                return true;
            }
            self.home.set_active_tab(0);
            return self.reload_home_tab();
        }
        // 详情页展开的线路下拉是页内一层：返回先收起它，再离开详情。
        if self.screen == Screen::Detail
            && self
                .detail
                .as_mut()
                .is_some_and(DetailState::close_line_menu)
        {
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
        self.cancel_request();
        let next = match self.screen {
            Screen::History | Screen::Favorites | Screen::Settings => Screen::Me,
            Screen::Sources => std::mem::replace(&mut self.sources_back, Screen::Me),
            Screen::Browse => std::mem::replace(&mut self.browse_back, Screen::Home),
            Screen::List => std::mem::replace(&mut self.list_back, Screen::Browse),
            Screen::Detail => std::mem::replace(&mut self.detail_back, Screen::Home),
            Screen::Cast => std::mem::replace(&mut self.cast_back, Screen::Settings),
            Screen::License => Screen::Settings,
            Screen::Epg => Screen::Live,
            Screen::AudioEffect | Screen::VoiceSubtitle => Screen::Player,
            _ => Screen::Home,
        };
        self.screen = next;
        if self.screen == Screen::Me {
            self.sync_me_summary();
        }
        if self.screen == Screen::Home {
            if pholix_ui::responsive::uses_leanback_nav() {
                self.home_menu = Some(0);
            }
            self.refresh_home_history();
            self.resume_home_tab();
        }
        true
    }
    /// 浮层页面：清掉浮层状态再回到宿主屏幕。
    pub(crate) fn back_overlay(&mut self) -> bool {
        self.cancel_request();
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
        self.cancel_request();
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
                self.sniff_pending = None;
                self.sniff_resume = None;
                self.cancel_translation_task();
                if self.screen == Screen::Player && self.player_back == Screen::Detail {
                    self.finish_player_for_detail();
                }
                #[cfg(not(target_arch = "wasm32"))]
                self.clear_pcm();
                if let Some(clip) = self.media.take() {
                    clip.pause();
                }
                self.media_playback = None;
                self.screen = self.player_back;
                if self.screen == Screen::Home {
                    if pholix_ui::responsive::uses_leanback_nav() {
                        self.home_menu = Some(0);
                    }
                    self.refresh_home_history();
                    self.resume_home_tab();
                }
                true
            }
        }
    }
    /// 后台任务完成；返回状态是否变化。
    pub(crate) fn apply_loaded(&mut self, loaded: Loaded) -> bool {
        let failed = matches!(loaded, Loaded::Failed(_));
        self.pending = None;
        if !failed {
            self.retry_action = None;
        }
        if matches!(
            self.screen,
            Screen::Home | Screen::Browse | Screen::List | Screen::Detail | Screen::Player
        ) {
            self.mark_site_health(!failed);
        }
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
            Loaded::CategoryPages(pages) => self.apply_category_pages(pages),
            Loaded::DetailSources(sources) => self.apply_loaded_detail_sources(sources),
            Loaded::Search(hits) => {
                if self.search.is_none() {
                    return false;
                }
                let hits = feature_search_hits(hits);
                self.queue_search_covers(&hits);
                if let Some(search) = self.search.as_mut() {
                    search.set_hits(hits);
                }
                self.sync_card_favorites();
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
    /// 分类聚合一轮站点结果：更新游标、轮询取片、按片名去重合并；不够一页且全部成功时自动续拉。
    pub(crate) fn apply_category_pages(&mut self, pages: Vec<catalog::CategoryPage>) -> bool {
        if !(self.screen == Screen::Home && self.home.active_tab() > 0) {
            return false;
        }
        let Some(feed) = self.category_feed.as_mut() else {
            return false;
        };
        let append = self.list_append;
        let batch = feed.accept(pages, catalog::CATEGORY_PAGE_SIZE);
        let has_more = feed.has_more();
        let can_continue =
            batch.failed == 0 && (batch.ok > 0 || batch.attempted == 0) && feed.has_pending();
        let new_count = batch.items.len();
        let failed = batch.failed;
        let ok = batch.ok;
        let error = batch.error;
        // 全新加载且全部来源失败：走错误页；已有列表时保留内容，等用户再点加载或重试。
        if ok == 0 && failed > 0 && self.list.is_none() {
            self.list_append = false;
            self.set_error(
                error.unwrap_or_else(|| pholix_ui::t!("app.network_error_generic").to_owned()),
            );
            return true;
        }
        let new_items: Vec<(pholix_core::model::Vod, ListOrigin)> = batch
            .items
            .into_iter()
            .map(|hit| {
                (
                    hit.vod,
                    ListOrigin {
                        site: hit.site,
                        refs: hit.refs,
                    },
                )
            })
            .collect();
        if append && let Some(list) = self.list.as_mut() {
            let from = list.items().len();
            list.append_sourced(new_items);
            for merged in batch.merged {
                list.merge_source(merged.index, &merged.vod, &merged.site);
            }
            list.set_has_more(has_more);
            self.queue_list_covers(from);
        } else {
            let title = self
                .current_category
                .as_ref()
                .map_or_else(String::new, |category| category.type_name.clone());
            let mut list = ListState::new_sourced(title, new_items);
            for merged in batch.merged {
                list.merge_source(merged.index, &merged.vod, &merged.site);
            }
            list.set_has_more(has_more);
            self.list = Some(list);
            self.reset_covers();
            self.queue_list_covers(0);
        }
        self.sync_card_favorites();
        self.list_append = false;
        if can_continue && new_count < catalog::CATEGORY_PAGE_SIZE {
            return self.request_category_feed(true);
        }
        true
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
            Screen::Home if self.home.active_tab() > 0 => {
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
        self.sync_card_favorites();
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
        self.sync_card_favorites();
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
        if let Some(site) = self.current_site.as_ref() {
            detail.set_primary_source(site.name.clone());
        }
        self.rev_sort = false;
        self.rev_play = false;
        let key = pholix_core::browse::work_key(detail.vod());
        detail.set_favorite(self.history_db.is_favorite(&key));
        let mut resume = None;
        if let Some(record) = self.history_db.load(&key) {
            self.rev_sort = record.rev_sort;
            self.rev_play = record.rev_play;
            if record.rev_sort {
                detail.reverse_episodes();
            }
            // 与起播续播同一口径：时长未知或已播完（进度归零）时不显示「继续播放」。
            if record.duration > 0 {
                resume = Some((record.vod_flag, record.episode_url, record.position));
            }
        }
        if let Some((flag, url, position)) = resume {
            detail.restore_resume(flag.as_deref(), url.as_deref().unwrap_or(""), position);
        }
        self.detail = Some(detail);
        self.reset_covers();
        self.enqueue_cover(CoverSlot::Detail, &pic, &headers);
        if self.detail_sources.is_empty() {
            self.detail_sources_pending = None;
        } else {
            let refs = std::mem::take(&mut self.detail_sources);
            self.detail_sources_pending = catalog::detail_many(refs, self.wake.0.clone());
        }
        if self.detail_autoplay {
            self.detail_autoplay = false;
            let _ = self.play_selected();
        }
        true
    }
    /// 其它来源的详情到达：线路并进当前详情页，同名线路聚类并挂来源标签。
    pub(crate) fn apply_loaded_detail_sources(
        &mut self,
        sources: Vec<(pholix_core::work::SourceRef, pholix_core::model::Vod)>,
    ) -> bool {
        if self.screen != Screen::Detail {
            return false;
        }
        let Some(detail) = self.detail.as_mut() else {
            return false;
        };
        let mut changed = false;
        for (source, vod) in sources {
            changed |= detail.add_source(&source, &vod);
        }
        changed
    }
    /// 选中多来源线路时把当前片源切到该线路的来源站点（起播、请求头与历史都跟着走）。
    pub(crate) fn sync_detail_line_site(&mut self) -> bool {
        let Some(site) = self
            .detail
            .as_ref()
            .and_then(DetailState::selected_flag_source)
            .map(|source| source.site.clone())
        else {
            return false;
        };
        if self
            .current_site
            .as_ref()
            .is_some_and(|current| current.key == site.key)
        {
            return false;
        }
        self.current_site = Some(site);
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
            let retry = RetryAction::Parse {
                parse: parse.clone(),
                url: source.to_owned(),
                header: play.header.clone(),
            };
            self.set_request(
                catalog::parse_json(
                    parse,
                    source.to_owned(),
                    play.header.clone(),
                    self.wake.0.clone(),
                ),
                retry,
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

/// 从错误文本里取主机名，供用户判断是哪个片源不可达。
fn error_host(message: &str) -> Option<&str> {
    message
        .find("http://")
        .or_else(|| message.find("https://"))
        .map(|start| &message[start..])
        .and_then(|url| url.split_once("://").map(|(_, rest)| rest))
        .map(|rest| {
            rest.split(['/', ')', ' ', '\n'])
                .next()
                .unwrap_or(rest)
                .trim()
        })
        .filter(|host| !host.is_empty())
}

/// 把底层错误转成用户可读、可执行的中文提示；原始错误仍保留在日志中。
fn friendly_error(message: &str) -> String {
    let lower = message.to_ascii_lowercase();
    let host = error_host(message);
    let plugin_unsupported = (message.contains("插件")
        && (message.contains("不支持")
            || message.contains("无法运行")
            || message.contains("需要 Java")
            || message.contains("需要 Node")
            || message.contains("加载失败")))
        || message.contains("Java 插件")
        || message.contains("Node 插件")
        || message.contains("需要 Java 运行时")
        || message.contains("需要 Node 运行时");
    if plugin_unsupported {
        return pholix_ui::tf!("app.plugin_error", ("message", &message.trim()));
    }
    let is_timeout =
        lower.contains("timed out") || lower.contains("timeout") || message.contains("超时");
    if is_timeout {
        return match host {
            Some(host) => pholix_ui::tf!("app.timeout_error", ("host", &host)),
            None => pholix_ui::t!("app.timeout_error_generic").to_owned(),
        };
    }
    let is_network = [
        "error sending request",
        "connection refused",
        "connection reset",
        "dns error",
        "connect error",
    ]
    .iter()
    .any(|needle| lower.contains(needle));
    if is_network {
        return match host {
            Some(host) => pholix_ui::tf!("app.network_error", ("host", &host)),
            None => pholix_ui::t!("app.network_error_generic").to_owned(),
        };
    }
    let is_parse = lower.contains("invalid json")
        || lower.contains("expected value")
        || lower.contains("eof while parsing")
        || message.contains("解析失败")
        || message.contains("无法解析")
        || message.contains("没有返回地址");
    if is_parse {
        return pholix_ui::t!("app.parse_error").to_owned();
    }
    message.to_owned()
}
