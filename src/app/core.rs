//! 外壳核心状态迁移：配置/站点切换、播放与页面跳转。
//!
//! 从 `app.rs` 拆出的第二个 `impl AppState` 块；方法提为 pub(crate)，
//! 供 keys/tap/poll 等子模块调用。

use super::*;

impl AppState {
    /// 打开播放页的线路/选集浮层；直播与纯投屏没有可选项。
    pub(crate) fn open_picker(&mut self, kind: PickerKind) -> bool {
        if self.player_from_live || !self.player_returns_to_detail() || self.detail.is_none() {
            return false;
        }
        if let Some(detail) = self.detail.as_mut() {
            detail.sync_episode_range();
        }
        self.picker = Some(kind);
        self.screen = Screen::Picker;
        true
    }

    /// 记录一次播放页交互：立即显示控件并重新计时。
    pub(crate) fn note_player_interaction(&mut self) {
        if self.screen == Screen::Player {
            self.player_controls_at = -1.0;
            self.player_controls_visible = true;
            self.player_controls_manually_hidden = false;
        }
    }

    /// 点画面两侧：切显隐工具栏（业界惯例——中间管播放，两侧管界面）。
    pub(crate) fn toggle_player_controls(&mut self) {
        if self.screen == Screen::Player {
            if self.player_controls_visible {
                self.hide_player_controls();
            } else {
                self.note_player_interaction();
            }
        }
    }

    /// 单击画布收起控制栏：非全屏也生效，直到下一次交互/暂停/展开面板重新唤出。
    pub(crate) fn hide_player_controls(&mut self) {
        if self.screen == Screen::Player {
            self.player_controls_visible = false;
            self.player_controls_manually_hidden = true;
            self.player_volume_open = false;
        }
    }

    /// 设置播放页全屏状态并同步给窗口；请求失败时状态仍一致（布局与显隐用同一份状态）。
    pub(crate) fn set_player_fullscreen(&mut self, active: bool, tx: &mut Tx) {
        self.player_fullscreen = active;
        tx.set_full_screen(active);
        // Rune 的 Android 宿主只做边到边布局，不隐藏系统栏；沉浸式要自己调系统 API。
        // 系统栏属于体验层：失败不阻断进入全屏，但要留一条日志给真机排查。
        #[cfg(target_os = "android")]
        if let Err(error) = pholix_platform::android::set_system_bars_hidden(active) {
            eprintln!("android system bars: {error}");
        }
        // 全屏的方向跟着片源走：宽画面直接横屏全屏，竖画面（如竖屏短剧）竖屏全屏，
        // 不做一律横屏——那会把竖片拉成一圈黑边。退出全屏回到 app 自己的方向，
        // 也就是启动时按屏幕硬件记下的那个方向。
        #[cfg(target_os = "android")]
        {
            let target = if active {
                let landscape = super::player::fullscreen_landscape(
                    self.media.as_ref().and_then(rune::Player::natural_size),
                );
                Some(landscape)
            } else {
                self.player_landscape.or(self.app_landscape)
            };
            if let Err(error) = pholix_platform::orientation::set_landscape(target) {
                eprintln!("android orientation: {error}");
            }
        }
        // 手机上「全屏」就是横屏、「退出全屏」就是竖屏：这是用户对全屏的唯一预期，
        // 不该让用户自己去拨系统旋转开关。桌面与电视不做方向切换。

        if self.screen == Screen::Player {
            self.note_player_interaction();
        }
        tx.request_poll();
    }

    /// 播放页快捷键切换全屏。
    pub(crate) fn toggle_player_fullscreen(&mut self, tx: &mut Tx) {
        let next = !self.player_fullscreen;
        self.set_player_fullscreen(next, tx);
    }

    /// 每帧刷新播放页控件显隐：非全屏常显；全屏下只有播放中且 3 秒无操作才隐藏；
    /// 暂停、缓冲、展开「更多设置」或鼠标悬停在底栏上时保持显示。返回显隐是否变化。
    pub(crate) fn refresh_player_controls(&mut self, now: f64) -> bool {
        let playing = self
            .media
            .as_ref()
            .is_some_and(|clip| clip.state() == rune::PlayerState::Playing);
        let controls = self.refresh_player_controls_when(now, playing);
        self.refresh_player_lock_when(now) || controls
    }

    /// [`Self::refresh_player_controls`] 的纯判定部分，方便单测覆盖播放/暂停分支。
    /// 锁屏时解锁图标此刻是否显示。未锁屏时恒为 `false`：解锁图标只在锁屏中有意义。
    pub(crate) fn player_lock_revealed(&self) -> bool {
        // `INFINITY` 是「刚点了画面、还没开始计时」的标记，这一帧不画。
        self.player_locked
            && self
                .player_lock_reveal_at
                .is_some_and(|shown_at| shown_at.is_finite())
    }

    /// 点画面时临时唤出解锁图标（只在锁屏中生效）。
    ///
    /// 事件回调里拿不到单调时钟，所以这里只立一个「待显示」标记，由下一帧的
    /// [`Self::refresh_player_lock_when`] 盖上时间戳；回调随后 `request_poll`，不会漏帧。
    pub(crate) fn reveal_player_lock(&mut self) {
        if self.player_locked {
            self.player_lock_reveal_at = Some(f64::INFINITY);
        }
    }

    /// 解锁图标：待显示的盖上当前时刻，显示超过 [`PLAYER_LOCK_REVEAL_SECS`] 就隐藏。返回状态是否变化。
    pub(crate) fn refresh_player_lock_when(&mut self, now: f64) -> bool {
        if !self.player_locked {
            // 解锁时清掉残留的标记：解锁后不再有「临时显示」这回事。
            self.player_lock_reveal_at = None;
            return false;
        }
        match self.player_lock_reveal_at {
            // INFINITY 是「刚点了画面」的标记：此刻开始计时，并报告变化让界面画出图标。
            Some(f64::INFINITY) => {
                self.player_lock_reveal_at = Some(now);
                true
            }
            Some(shown_at) if now - shown_at >= PLAYER_LOCK_REVEAL_SECS => {
                self.player_lock_reveal_at = None;
                true
            }
            Some(_) => false,
            None => false,
        }
    }

    pub(crate) fn refresh_player_controls_when(&mut self, now: f64, playing: bool) -> bool {
        if self.screen != Screen::Player {
            let changed = !self.player_controls_visible;
            self.player_controls_visible = true;
            self.player_controls_at = -1.0;
            return changed;
        }
        if !playing
            || self.player_more
            || self.player_remote_menu.is_some()
            || self.player_dock_hover
        {
            let changed = !self.player_controls_visible;
            self.player_controls_visible = true;
            self.player_controls_manually_hidden = false;
            self.player_controls_at = now;
            return changed;
        }
        // 单击画布收起后保持收起：非全屏默认常显，但用户主动收起优先。
        if self.player_controls_manually_hidden {
            let changed = self.player_controls_visible;
            self.player_controls_visible = false;
            return changed;
        }
        if !self.player_fullscreen {
            let changed = !self.player_controls_visible;
            self.player_controls_visible = true;
            self.player_controls_at = -1.0;
            return changed;
        }
        if self.player_controls_at < 0.0 {
            self.player_controls_at = now;
            let changed = !self.player_controls_visible;
            self.player_controls_visible = true;
            return changed;
        }
        if self.player_controls_visible
            && now - self.player_controls_at >= PLAYER_CONTROLS_IDLE_SECS
        {
            self.player_controls_visible = false;
            self.player_volume_open = false;
            self.player_dock_hover = false;
            return true;
        }
        false
    }

    /// 轮询流式搜索：先到先上屏，过期关键词的批次丢弃，`Done` 或断连结束等待。
    pub(crate) fn poll_search_stream(&mut self) -> bool {
        let Some((keyword, rx)) = self.search_stream.take() else {
            return false;
        };
        let mut dirty = false;
        let mut keep = true;
        loop {
            match rx.try_recv() {
                Ok(catalog::SearchEvent::Batch(hits)) => {
                    if self
                        .search
                        .as_ref()
                        .is_some_and(|search| search.is_query(&keyword))
                    {
                        let hits = feature_search_hits(hits);
                        self.queue_search_covers(&hits);
                        if let Some(search) = self.search.as_mut() {
                            search.append_hits(hits);
                        }
                        dirty = true;
                    }
                }
                Ok(catalog::SearchEvent::Done) => {
                    if let Some(search) = self.search.as_mut()
                        && search.is_query(&keyword)
                    {
                        search.finish_search();
                        dirty = true;
                    }
                    keep = false;
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    if let Some(search) = self.search.as_mut()
                        && search.is_query(&keyword)
                    {
                        search.finish_search();
                        dirty = true;
                    }
                    keep = false;
                    break;
                }
            }
        }
        if keep {
            self.search_stream = Some((keyword, rx));
        }
        dirty
    }

    /// 所有线路都失败后，搜索同名影片的其他源；返回是否发起了搜索。
    pub(crate) fn try_source_fallback(&mut self) -> bool {
        if self.fallback_stage.is_some() || self.screen != Screen::Player || self.player_from_live {
            return false;
        }
        let Some(detail) = self.detail.as_ref() else {
            return false;
        };
        let keyword = detail.vod().vod_name.trim().to_owned();
        if keyword.is_empty() {
            return false;
        }
        if self.fallback_keyword != keyword {
            self.fallback_keyword.clone_from(&keyword);
            self.fallback_failed.clear();
            self.fallback_exhausted = false;
        }
        let sites: Vec<Site> = self
            .home
            .sites()
            .iter()
            .filter(|site| site.searchable != Some(0) && site.changeable != Some(0))
            .cloned()
            .collect();
        if sites.is_empty() {
            return false;
        }
        let Some(rx) = catalog::search_all(sites, keyword, self.wake.0.clone()) else {
            return false;
        };
        self.fallback_episode = detail
            .selected_episode()
            .map_or_else(String::new, |episode| episode.name.clone());
        self.fallback_resume_ms = self
            .media
            .as_ref()
            .map_or(0, |clip| resume_position_ms(clip.time(), clip.duration()));
        self.error = Some(pholix_ui::t!("player.all_lines_failed").to_owned());
        self.fallback_hits.clear();
        self.fallback_stage = Some(FallbackStage::Search(rx));
        true
    }

    /// 轮询自动换源：搜索结果 → 逐条拉详情 → 接续播放。
    pub(crate) fn poll_source_fallback(&mut self) -> bool {
        let Some(stage) = self.fallback_stage.take() else {
            return false;
        };
        match stage {
            FallbackStage::Search(rx) => self.poll_fallback_search(rx),
            FallbackStage::Detail {
                site,
                episode,
                from_key,
                rx,
            } => self.poll_fallback_detail(site, &episode, from_key, rx),
        }
    }

    /// 换源搜索的结果：命中就换片，失败就记错，空着就把通道放回。
    pub(crate) fn poll_fallback_search(&mut self, rx: Receiver<Loaded>) -> bool {
        match rx.try_recv() {
            Ok(Loaded::Search(hits)) => {
                if self.screen != Screen::Player {
                    return false;
                }
                let (site_key, vod_id) = self
                    .current_site
                    .as_ref()
                    .zip(self.detail.as_ref())
                    .map_or((String::new(), String::new()), |(site, detail)| {
                        (site.key.clone(), detail.vod().vod_id.clone())
                    });
                self.fallback_hits = source_fallback_hits(
                    hits,
                    &self.fallback_keyword,
                    &site_key,
                    &vod_id,
                    &self.fallback_failed,
                );
                self.next_fallback_source()
            }
            Ok(Loaded::Failed(message)) => {
                self.error = Some(pholix_ui::tf!(
                    "player.fallback_search_failed",
                    ("message", &message)
                ));
                true
            }
            Ok(_) => false,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.fallback_stage = Some(FallbackStage::Search(rx));
                false
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.error = Some(pholix_ui::t!("player.fallback_search_failed_plain").to_owned());
                true
            }
        }
    }

    /// 候选源详情：页面对得上就起播，否则继续下一个候选。
    pub(crate) fn poll_fallback_detail(
        &mut self,
        site: Box<Site>,
        episode: &str,
        from_key: String,
        rx: Receiver<Loaded>,
    ) -> bool {
        match rx.try_recv() {
            Ok(Loaded::Detail { vod, danmaku }) => {
                if self.screen != Screen::Player || self.history_key != from_key {
                    return false;
                }
                self.set_danmaku_sources(danmaku);
                self.play_fallback_detail(*vod, *site, episode)
            }
            Ok(Loaded::Failed(_)) | Ok(_) => self.next_fallback_source(),
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.fallback_stage = Some(FallbackStage::Detail {
                    site,
                    episode: episode.to_owned(),
                    from_key,
                    rx,
                });
                false
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.next_fallback_source(),
        }
    }

    /// 取下一部候选源并拉详情；候选耗尽时给出错误。
    pub(crate) fn next_fallback_source(&mut self) -> bool {
        while !self.fallback_hits.is_empty() {
            let hit = self.fallback_hits.remove(0);
            if hit.vod.vod_id.is_empty() {
                continue;
            }
            let key = source_key(&hit.site, &hit.vod.vod_id);
            if !self.fallback_failed.insert(key) {
                continue;
            }
            let Some(rx) = catalog::detail(
                hit.site.clone(),
                hit.vod.vod_id.clone(),
                self.wake.0.clone(),
            ) else {
                continue;
            };
            self.fallback_stage = Some(FallbackStage::Detail {
                site: Box::new(hit.site),
                episode: self.fallback_episode.clone(),
                from_key: self.history_key.clone(),
                rx,
            });
            self.fallback_exhausted = false;
            self.error = Some(pholix_ui::tf!(
                "player.switching_source",
                ("name", &hit.vod.vod_name)
            ));
            return true;
        }
        self.fallback_exhausted = true;
        self.error = Some(pholix_ui::t!("player.no_fallback_source").to_owned());
        true
    }

    /// 用新源详情接续播放；按剧集名选同集，失败则换下一个源。
    pub(crate) fn play_fallback_detail(
        &mut self,
        vod: pholix_core::model::Vod,
        site: Site,
        episode: &str,
    ) -> bool {
        let pic = vod.vod_pic.clone();
        let headers = site.header.clone();
        let mut detail = DetailState::new(vod);
        let Some((flag, index)) = fallback_episode_indices(detail.flags(), episode) else {
            return self.next_fallback_source();
        };
        if !detail.select_flag(flag) || !detail.select_episode(index) {
            return self.next_fallback_source();
        }
        self.current_site = Some(site);
        self.detail = Some(detail);
        self.reset_covers();
        self.enqueue_cover(CoverSlot::Detail, &pic, &headers);
        self.error = None;
        let resume = self.fallback_resume_ms;
        if self.play_selected() {
            true
        } else {
            self.result_position_ms = 0;
            self.fallback_resume_ms = resume;
            self.next_fallback_source()
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn send_playback_report(&self, _payload: String) {}

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn search_more_subtitles_async(&mut self, cursor: SubtitleCursor) {
        let assrt_token = self
            .settings
            .settings()
            .subtitle_token(pholix_subtitle::service::Service::Assrt)
            .to_owned();
        let outcome = match cursor {
            SubtitleCursor::SubtitleDb(query, offset) => search_subtitle_db_page(&query, offset)
                .map(|(items, next)| {
                    (
                        items.into_iter().map(sub_from_item).collect(),
                        next.map(|next| SubtitleCursor::SubtitleDb(query, next)),
                    )
                }),
            SubtitleCursor::Assrt(query, offset) => search_assrt_page(&query, &assrt_token, offset)
                .map(|(items, next)| {
                    (
                        items.into_iter().map(sub_from_item).collect(),
                        next.map(|next| SubtitleCursor::Assrt(query, next)),
                    )
                }),
        };
        let (tx, rx) = mpsc::channel();
        let _ = tx.send(outcome);
        self.subtitle_search = Some(rx);
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn search_subtitles_async(&mut self, query: pholix_subtitle::service::Query) {
        let settings = self.settings.settings();
        let batch = fetch_online_subtitles(query, &settings);
        let (tx, rx) = mpsc::channel();
        let _ = tx.send(batch);
        self.subtitle_search = Some(rx);
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn fetch_subtitle_text(&mut self, url: String, format: pholix_subtitle::Format) {
        let key = self
            .settings
            .settings()
            .subtitle_token(pholix_subtitle::service::Service::SubSource)
            .to_owned();
        let cues = fetch_subtitle_bytes(&url, &key)
            .and_then(|bytes| {
                pholix_subtitle::parse(&String::from_utf8_lossy(&bytes), format)
                    .map_err(|error| error.to_string())
                    .map_err(|error| error.to_string())
            })
            .unwrap_or_default();
        let (tx, rx) = mpsc::channel();
        let _ = tx.send(SubtitlePayload::Cues(cues));
        self.subtitle_pending = Some(rx);
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn translate_subtitles(&mut self) {
        if self.subtitles.is_empty() {
            self.subtitle_note = pholix_ui::t!("translate.err_nothing_to_translate").to_owned();
            return;
        }
        let settings = self.settings.settings();
        let backends = translation_backends(&settings, &self.chatgpt_account);
        if backends.is_empty() {
            self.subtitle_note = pholix_ui::t!("translate.err_services_disabled").to_owned();
            return;
        }
        if self.translation_task.is_some() {
            self.subtitle_note = pholix_ui::t!("translate.in_progress").to_owned();
            return;
        }
        let cues = self.subtitles.clone();
        let language = subtitle_translate_language(&settings);
        if let Some(translated) = self.cached_translation(&cues, &language, &backends) {
            self.apply_translated_subtitle(&language, translated);
            self.subtitle_note = pholix_ui::tf!("translate.done_cached", ("language", &language));
            return;
        }
        let task = Arc::new(TranslationTask::default());
        self.translation_task = Some(Arc::clone(&task));
        self.translation_progress_shown = (0, 0);
        let mut chatgpt = None;
        let payload = match translate_backends(&cues, &language, &backends, &task, &mut chatgpt) {
            Ok((translated, index)) => {
                let cache_key = backends
                    .get(index)
                    .map(|backend| translation_backend_cache_key(backend, &language, &cues));
                SubtitlePayload::Translated {
                    target: language,
                    cues: translated,
                    cache_key,
                    chatgpt,
                }
            }
            Err(message) => {
                SubtitlePayload::Failed(pholix_ui::tf!("translate.failed", ("error", &message)))
            }
        };
        let (tx, rx) = mpsc::channel();
        let _ = tx.send(payload);
        self.subtitle_pending = Some(rx);
        self.subtitle_note = pholix_ui::t!("translate.in_progress").to_owned();
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn fetch_subtitle_zip(&mut self, url: String) {
        let key = self
            .settings
            .settings()
            .subtitle_token(pholix_subtitle::service::Service::SubSource)
            .to_owned();
        let entries = fetch_subtitle_bytes(&url, &key)
            .ok()
            .and_then(|bytes| pholix_subtitle::archive::extract_all(&bytes).ok())
            .unwrap_or_default();
        let (tx, rx) = mpsc::channel();
        let _ = tx.send(SubtitlePayload::Archive {
            url: url.clone(),
            entries,
        });
        self.subtitle_pending = Some(rx);
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn fetch_open_subtitles_subtitle(
        &mut self,
        placeholder: String,
        file_id: u64,
        key: String,
        name: String,
    ) {
        let payload = match resolve_open_subtitles_link(file_id, &key, &name) {
            Ok(link) => {
                let cues = fetch_subtitle_bytes(&link, "")
                    .and_then(|bytes| {
                        pholix_subtitle::parse(
                            &pholix_subtitle::decode(&bytes),
                            pholix_subtitle::Format::Srt,
                        )
                        .map_err(|error| error.to_string())
                    })
                    .unwrap_or_default();
                SubtitlePayload::Resolved {
                    placeholder,
                    link,
                    cues,
                }
            }
            Err(message) => SubtitlePayload::Failed(message),
        };
        let (tx, rx) = mpsc::channel();
        let _ = tx.send(payload);
        self.subtitle_pending = Some(rx);
    }

    /// 本机稳定设备标识；DLNA UDN 与 `/device` 扫描共用，首次生成后落盘。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn ensure_device_uuid(&mut self) -> String {
        if self.settings.dlna_uuid().is_empty() {
            let uuid = new_renderer_uuid();
            self.settings.set_dlna_uuid(uuid.clone());
            save_settings(self.settings.settings());
            uuid
        } else {
            self.settings.dlna_uuid().to_owned()
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn sync_cast_receive(&mut self) -> bool {
        false
    }

    /// 网页遥控截图：请求下一帧并回传 PNG 字节。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn capture_screenshot(
        &mut self,
        tx: &mut Tx,
        request: pholix_remote::ScreenshotRequest,
    ) {
        tx.capture_frame(move |state: &mut Self, result, _tx: &mut Tx| match result {
            Ok(pixels) => match pixels.to_png() {
                Some(png) => request.reply(Ok(png)),
                None => {
                    state.push_log(pholix_ui::t!("remote.screenshot_encode_failed"));
                    request.reply(Err(
                        pholix_ui::t!("remote.screenshot_encode_error").to_owned()
                    ));
                }
            },
            Err(error) => {
                state.push_log(pholix_ui::tf!(
                    "remote.screenshot_failed",
                    ("error", &error)
                ));
                request.reply(Err(error.to_string()));
            }
        });
    }

    /// 接收局域网同步：解析 History/Keep JSON 数组并按主键合并进本地库。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn apply_sync(
        &mut self,
        kind: pholix_remote::SyncKind,
        force: bool,
        targets: &str,
    ) -> bool {
        match kind {
            pholix_remote::SyncKind::History => {
                match serde_json::from_str::<Vec<pholix_store::model::HistoryRecord>>(targets) {
                    Ok(records) => {
                        let count = records
                            .iter()
                            .filter(|record| !record.key.is_empty())
                            .count();
                        self.history_db.sync_history(&records, force);
                        self.history_state = None;
                        self.push_log(pholix_ui::tf!(
                            "log.sync_receive_history",
                            ("count", &count),
                            (
                                "suffix",
                                &if force {
                                    pholix_ui::t!("remote.overwrite_suffix")
                                } else {
                                    ""
                                }
                            )
                        ));
                        true
                    }
                    Err(_) => {
                        self.set_error(pholix_ui::t!("remote.invalid_history"));
                        true
                    }
                }
            }
            pholix_remote::SyncKind::Keep => {
                match serde_json::from_str::<Vec<pholix_store::model::KeepRecord>>(targets) {
                    Ok(records) => {
                        let count = records
                            .iter()
                            .filter(|record| !record.key.is_empty())
                            .count();
                        self.history_db.sync_keeps(&records, force);
                        self.favorites_state = None;
                        self.sync_card_favorites();
                        self.push_log(pholix_ui::tf!(
                            "log.sync_receive_keep",
                            ("count", &count),
                            (
                                "suffix",
                                &if force {
                                    pholix_ui::t!("remote.overwrite_suffix")
                                } else {
                                    ""
                                }
                            )
                        ));
                        true
                    }
                    Err(_) => {
                        self.set_error(pholix_ui::t!("remote.invalid_keep"));
                        true
                    }
                }
            }
        }
    }

    /// 发送本机历史/收藏到局域网设备。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn send_sync(
        &mut self,
        kind: pholix_remote::SyncKind,
        force: bool,
        device: &str,
    ) -> bool {
        let Some((form, count)) = self.sync_send_form(kind) else {
            self.set_error(pholix_ui::t!("remote.invalid_sync"));
            return true;
        };
        let label = match kind {
            pholix_remote::SyncKind::History => pholix_ui::t!("remote.sync_history_label"),
            pholix_remote::SyncKind::Keep => pholix_ui::t!("favorites.title"),
        };
        self.push_log(pholix_ui::tf!(
            "log.sync_send",
            ("device", &device),
            ("label", &label),
            ("count", &count),
            (
                "suffix",
                &if force {
                    pholix_ui::t!("remote.overwrite_suffix")
                } else {
                    ""
                }
            )
        ));
        let wake = self.wake.0.clone();
        let target = device.to_owned();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = post_sync(&target, kind, force, &form);
            let _ = tx.send(result);
            if let Some(wake) = wake {
                wake();
            }
        });
        self.sync_send = Some(rx);
        true
    }

    /// 组装发送表单：历史带 `config` + `targets`，收藏带 `targets` + `configs`（cid 对齐配置 id）。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn sync_send_form(
        &self,
        kind: pholix_remote::SyncKind,
    ) -> Option<(Vec<(String, String)>, usize)> {
        let mut config = self.sync_config_record();
        match kind {
            pholix_remote::SyncKind::History => {
                let records = self.history_db.all_histories();
                let count = records.len();
                let form = vec![
                    ("config".to_owned(), serde_json::to_string(&config).ok()?),
                    ("targets".to_owned(), serde_json::to_string(&records).ok()?),
                ];
                Some((form, count))
            }
            pholix_remote::SyncKind::Keep => {
                config.id = 1;
                let mut keeps = self.history_db.all_vod_keeps();
                for keep in &mut keeps {
                    keep.cid = 1;
                }
                let count = keeps.len();
                let form = vec![
                    ("targets".to_owned(), serde_json::to_string(&keeps).ok()?),
                    (
                        "configs".to_owned(),
                        serde_json::to_string(&vec![config]).ok()?,
                    ),
                ];
                Some((form, count))
            }
        }
    }

    /// 当前配置记录：优先库内同地址的 Config 行，否则按设置里的配置地址合成一条。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn sync_config_record(&self) -> pholix_store::model::ConfigRecord {
        let url = self.settings.settings().config_url.trim().to_owned();
        let stored = self
            .history_db
            .0
            .as_ref()
            .and_then(|database| database.configs(0).ok())
            .and_then(|rows| {
                rows.iter()
                    .find(|row| row.url.as_deref() == Some(url.as_str()))
                    .or_else(|| rows.first())
                    .cloned()
            });
        stored.unwrap_or_else(|| pholix_store::model::ConfigRecord {
            id: 1,
            kind: 0,
            time: now_millis(),
            url: (!url.is_empty()).then_some(url),
            name: Some("Pholix".to_owned()),
            ..pholix_store::model::ConfigRecord::default()
        })
    }

    /// 接收局域网投屏：从 History JSON 取片名/地址/海报/进度直接起播，不切换当前站点配置。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn apply_cast(&mut self, history: &str, device: &str) -> bool {
        let cast = match parse_cast_history(history) {
            Ok(cast) => cast,
            Err(message) => {
                self.set_error(message);
                return true;
            }
        };
        let from = cast_device_name(device);
        self.push_log(pholix_ui::tf!(
            "log.cast_receive",
            ("from", &from),
            ("title", &cast.title)
        ));
        let site = self
            .home
            .sites()
            .iter()
            .find(|site| !cast.site_key.is_empty() && site.key == cast.site_key)
            .cloned();
        let header = site
            .as_ref()
            .map_or_else(std::collections::BTreeMap::new, |site| site.header.clone());
        self.current_site = site;
        self.detail = None;
        self.player_title = cast.title;
        self.player_artist = cast.artist;
        self.player_episode_label.clear();
        self.player_artwork = cast.artwork;
        self.player_from_live = false;
        self.fallback_resume_ms = 0;
        self.result_position_ms = cast.position_ms;
        self.enter_player();
        self.history_key.clear();
        self.episode_url = cast.url.clone();
        self.skip_segments.clear();
        self.clear_preload();
        self.start_player(&cast.url, &header, true);
        true
    }

    /// 遥控端请求打开本机文件：只接受字幕扩展名并直接挂到当前播放页；APK 安装不在本平台能力内。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn apply_remote_file(&mut self, path: &str) -> bool {
        if path.to_ascii_lowercase().ends_with(".apk") {
            self.set_error(pholix_ui::t!("remote.apk_unsupported"));
            return true;
        }
        if pholix_subtitle::Format::detect(path).is_none() {
            self.set_error(pholix_ui::t!("remote.file_subtitle_only"));
            return true;
        }
        if self.screen != Screen::Player {
            return false;
        }
        let name = std::path::Path::new(path)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("remote")
            .to_owned();
        let bytes = match std::fs::metadata(path).and_then(|meta| {
            if meta.len() > MAX_LOCAL_SUBTITLE_BYTES as u64 {
                Err(std::io::Error::other(pholix_ui::t!(
                    "subtitle.err_too_large"
                )))
            } else {
                std::fs::read(path)
            }
        }) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.subtitle_note = pholix_ui::tf!("subtitle.err_read_failed", ("error", &error));
                self.push_log(pholix_ui::tf!(
                    "log.remote_subtitle_failed",
                    ("error", &error)
                ));
                return true;
            }
        };
        match local_subtitle(&name, &bytes) {
            Ok(cues) => {
                self.push_log(pholix_ui::tf!(
                    "log.remote_subtitle_loaded",
                    ("name", &name)
                ));
                self.apply_local_subtitle(name, cues);
                true
            }
            Err(error) => {
                self.subtitle_note = error;
                true
            }
        }
    }

    /// 遥控端刷新请求：按目标重载当前页面的数据源。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn apply_refresh(&mut self, refresh: pholix_remote::Refresh) -> bool {
        use pholix_remote::Refresh;
        match refresh {
            Refresh::Home(site_key) => self.refresh_home(&site_key),
            Refresh::Live => self.refresh_live(),
            Refresh::Detail => self.refresh_detail(),
            Refresh::Player => self.refresh_player(),
            Refresh::Category => self.reload_active_category(),
            Refresh::Danmaku(path) => self.refresh_danmaku(path),
            Refresh::Subtitle(path) => self.refresh_subtitle(path),
        }
    }

    /// 远端要求刷新首页：换成目标站点的范围并重拉首页；已在首页就不重复入栈。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn refresh_home(&mut self, site_key: &str) -> bool {
        let Some(site) = self.home_site_for(site_key) else {
            return false;
        };
        self.jump_screen(Screen::Home);
        // 范围没变也要重拉：远端要的是刷新。
        self.set_home_scope(Some(site)) || self.start_home_feed()
    }

    /// 目标站点：指定 key 优先，空 key 时按当前页取选中站点。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn home_site_for(&self, site_key: &str) -> Option<Site> {
        if !site_key.is_empty() {
            return self
                .home
                .sites()
                .iter()
                .find(|site| site.key == site_key)
                .cloned()
                .or_else(|| {
                    self.current_site
                        .clone()
                        .filter(|site| site.key == site_key)
                });
        }
        if self.screen == Screen::Home {
            self.current_site.clone()
        } else {
            self.current_site
                .clone()
                .or_else(|| self.home.sites().first().cloned())
        }
    }

    /// 重新加载直播配置（后台执行）；直播页保持加载态，完成后自动回流。
    pub(crate) fn refresh_live(&mut self) -> bool {
        self.live = None;
        self.live_sources.clear();
        self.live_error = None;
        self.start_live_load();
        true
    }

    /// 重载详情页数据。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn refresh_detail(&mut self) -> bool {
        if self.screen != Screen::Detail {
            return false;
        }
        let (Some(site), Some(detail)) = (self.current_site.clone(), self.detail.as_ref()) else {
            return false;
        };
        let id = detail.vod().vod_id.clone();
        if id.is_empty() {
            return false;
        }
        self.error = None;
        let retry = RetryAction::Detail {
            site: site.clone(),
            id: id.clone(),
        };
        self.set_request(catalog::detail(site, id, self.wake.0.clone()), retry)
    }

    /// 刷新当前播放：有选集就重起当前集，否则用已记录的地址。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn refresh_player(&mut self) -> bool {
        if self.screen != Screen::Player {
            return false;
        }
        if self
            .detail
            .as_ref()
            .is_some_and(|detail| detail.selected_episode().is_some())
        {
            return self.play_selected();
        }
        let source = self.episode_url.clone();
        if source.is_empty() {
            return false;
        }
        let header = self.media_headers.clone();
        let preloadable = !self.player_from_live;
        self.error = None;
        self.start_player(&source, &header, preloadable);
        true
    }

    /// 远端指定弹幕地址：只接受插件或已支持的弹幕源。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn refresh_danmaku(&mut self, path: String) -> bool {
        if self.screen != Screen::Player {
            return false;
        }
        if !is_danmaku_source(&path) {
            self.set_error(pholix_ui::t!("danmaku_search.err_unsupported"));
            return true;
        }
        self.danmaku_sources.clear();
        self.danmaku_tracks = vec![path.clone()];
        self.danmaku_index = 0;
        self.load_danmaku(&path);
        true
    }

    /// 远端指定字幕地址：格式不认识就直接报错。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn refresh_subtitle(&mut self, path: String) -> bool {
        if self.screen != Screen::Player {
            return false;
        }
        let sub = pholix_core::model::Sub {
            url: path,
            ..pholix_core::model::Sub::default()
        };
        if track_format(&sub).is_none() && !is_zip_track(&sub) {
            self.set_error(pholix_ui::t!("subtitle.err_unsupported_url"));
            return true;
        }
        self.sub_tracks.push(sub);
        self.sub_index = self.sub_tracks.len() - 1;
        self.subtitle_on = true;
        self.subtitle_delay = 0.0;
        self.subtitle_note = pholix_ui::t!("subtitle.remote_loaded").to_owned();
        self.persist_play_prefs();
        self.fetch_subtitle();
        true
    }

    /// 接管外部地址（投屏、遥控推送、深链、分享）：清掉上一部影片的剧集/历史状态后起播。
    pub(crate) fn play_external(&mut self, source: &str, title: &str) {
        self.player_title = title.to_owned();
        self.player_artist.clear();
        self.player_episode_label.clear();
        self.player_artwork.clear();
        self.player_from_live = false;
        self.fallback_resume_ms = 0;
        self.result_position_ms = 0;
        self.enter_player();
        self.history_key.clear();
        self.episode_url.clear();
        self.skip_segments.clear();
        self.start_player(source, &std::collections::BTreeMap::new(), false);
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn pump_cast_receive(&mut self) -> bool {
        false
    }

    /// 导出整库备份；失败原因写回设置页提示。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn export_backup(&mut self) -> bool {
        let Some(db) = self.history_db.0.as_ref() else {
            self.settings.set_note(pholix_ui::t!("backup.err_no_db"));
            return true;
        };
        let Some(dir) = backup_dir() else {
            self.settings.set_note(pholix_ui::t!("backup.err_no_dir"));
            return true;
        };
        match pholix_store::backup_file::save(
            db,
            &dir,
            &pholix_store::backup_file::today(),
            backup_prefs(self.settings.settings()),
        ) {
            Ok(path) => {
                let name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("");
                self.settings
                    .set_note(pholix_ui::tf!("backup.exported", ("name", &name)));
            }
            Err(error) => self
                .settings
                .set_note(pholix_ui::tf!("backup.failed", ("error", &error))),
        }
        true
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn export_backup(&mut self) -> bool {
        self.settings
            .set_note(pholix_ui::t!("backup.web_unsupported"));
        true
    }

    /// 从最新备份恢复；当前页面数据在重启后刷新。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn import_backup(&mut self) -> bool {
        let Some(db) = self.history_db.0.as_ref() else {
            self.settings
                .set_note(pholix_ui::t!("backup.restore_no_db"));
            return true;
        };
        let Some(dir) = backup_dir() else {
            self.settings
                .set_note(pholix_ui::t!("backup.restore_no_dir"));
            return true;
        };
        if let Some(root) = dir.parent() {
            let _ = pholix_store::backup_file::migrate_legacy(root, &dir);
        }
        let files = pholix_store::backup_file::files(&dir).unwrap_or_default();
        let Some(path) = files.first() else {
            self.settings.set_note(pholix_ui::t!("backup.none"));
            return true;
        };
        match pholix_store::backup_file::restore(db, path) {
            Ok(backup) => {
                self.history_state = None;
                self.favorites_state = None;
                self.settings.set_note(pholix_ui::tf!(
                    "backup.restored",
                    ("count", &backup.history.len())
                ));
            }
            Err(error) => self
                .settings
                .set_note(pholix_ui::tf!("backup.restore_failed", ("error", &error))),
        }
        true
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn import_backup(&mut self) -> bool {
        self.settings
            .set_note(pholix_ui::t!("backup.web_unsupported"));
        true
    }

    /// 重新读取配置并切到对应入口；清掉旧站点状态。
    pub(crate) fn reload_config(&mut self) -> bool {
        self.cancel_request();
        self.depot = None;
        self.text_edit = None;
        let config_url = self.settings.settings().config_url;
        let (document, config_error) = load_config_preferring_with_error(&config_url);
        match document {
            ConfigDocument::Vod(config)
                if config.sites.is_empty() && config_error.is_none() && config_source_absent() =>
            {
                if let Some(cached) = read_cached_default_config() {
                    self.default_source_base = Some(cached.url);
                    self.adopt_config(cached.config);
                } else {
                    self.home = HomeState::new(Vec::new());
                    self.home_shelves.clear();
                    self.home_feed = None;
                    self.jump_screen(Screen::Home);
                    self.error = None;
                    if !cfg!(test) {
                        self.start_default_source();
                    }
                }
            }
            ConfigDocument::Vod(config) => {
                self.adopt_config(*config);
                self.home.set_config_error(config_error);
            }
            ConfigDocument::Depot(entries) => {
                let mut depot = DepotState::new(entries);
                depot.error = config_error;
                self.depot = Some(depot);
                self.home = HomeState::new(Vec::new());
                self.home_shelves.clear();
                self.home_feed = None;
                self.jump_screen(Screen::Home);
                self.error = None;
            }
        }
        true
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn start_update_action(&mut self, tx: &mut Tx) -> bool {
        self.open_update_page(tx)
    }

    /// 关闭更新页并回到进入前的页面；检查中关闭则不再自动弹回。
    pub(crate) fn close_update(&mut self) -> bool {
        if self.screen != Screen::Update {
            return false;
        }
        if self.update.stage == UpdateStage::Checking {
            self.update.dismissed = true;
            self.update.manual = false;
        }
        if self.update.stage == UpdateStage::Downloading {
            if let Some(cancel) = self.update.cancel.take() {
                cancel.store(true, Ordering::Relaxed);
            }
            self.update.rx = None;
            self.update.stage = UpdateStage::Available;
        }
        self.screen = self.pop_screen();
        true
    }

    pub(crate) fn handle_settings_action(&mut self) -> bool {
        let Some(action) = self.settings.take_action() else {
            return false;
        };
        match action {
            SettingsAction::Changed => self.apply_settings_changed(),
            SettingsAction::ReloadConfig
            | SettingsAction::ClearHistory
            | SettingsAction::ClearFavorites
            | SettingsAction::ExportAppData
            | SettingsAction::ImportAppData
            | SettingsAction::ExportSourceData
            | SettingsAction::ImportSourceData
            | SettingsAction::ExportAllData
            | SettingsAction::ImportAllData
            | SettingsAction::ExportBackup
            | SettingsAction::ImportBackup => self.handle_settings_maintenance(action),
            SettingsAction::ConfigUrl
            | SettingsAction::UserAgent
            | SettingsAction::DanmakuApiUrl => self.handle_settings_text(action),
            SettingsAction::SubtitleFont | SettingsAction::DanmakuFont => {
                self.handle_settings_font(action);
            }
            _ => self.handle_settings_page(action),
        }
        true
    }

    /// 设置改动落到播放器、弹幕轨道、字体与语言，并落盘。
    pub(crate) fn apply_settings_changed(&mut self) {
        let prefs = self.settings.settings();
        self.play_rate = prefs.speed;
        self.danmaku_on = prefs.danmaku;
        self.subtitle_on = prefs.subtitle;
        if let Some(clip) = self.media.as_ref() {
            clip.set_rate(prefs.speed);
        }
        self.danmaku_lanes = danmaku_lane_plan(&self.danmaku, f64::from(prefs.danmaku_seconds));
        if prefs.subtitle_font_file.is_empty() {
            self.subtitle_font_family = None;
        }
        if prefs.danmaku_font_file.is_empty() {
            self.danmaku_font_family = None;
        }
        pholix_ui::i18n::apply_language(&prefs.language);
        self.refresh_depot_names();
        apply_always_on_top(prefs.always_on_top);
        save_settings(prefs);
        self.sync_cast_receive();
        self.pump_cast_receive();
    }

    /// 自动生成的 Depot 名称随界面语言同步重译；自定义名称保持原样。
    pub(crate) fn refresh_depot_names(&mut self) {
        let Some(depot) = self.depot.as_mut() else {
            return;
        };
        for entry in &mut depot.entries {
            if let Some(key) = generated_depot_key(&entry.name) {
                entry.name = pholix_ui::i18n::text(key).to_owned();
            }
        }
    }

    /// 数据维护类动作：重载配置、清空记录、备份导入导出。
    pub(crate) fn handle_settings_maintenance(&mut self, action: SettingsAction) {
        match action {
            SettingsAction::ReloadConfig => {
                self.reload_config();
            }
            SettingsAction::ClearHistory => {
                self.clear_history_all();
            }
            SettingsAction::ClearFavorites => {
                self.clear_favorites_all();
            }
            SettingsAction::ExportAppData => {
                self.queue_data_transfer(DataScope::App, false);
            }
            SettingsAction::ImportAppData => {
                self.queue_data_transfer(DataScope::App, true);
            }
            SettingsAction::ExportSourceData => {
                self.queue_data_transfer(DataScope::Sources, false);
            }
            SettingsAction::ImportSourceData => {
                self.queue_data_transfer(DataScope::Sources, true);
            }
            SettingsAction::ExportAllData => {
                self.queue_data_transfer(DataScope::All, false);
            }
            SettingsAction::ImportAllData => {
                self.queue_data_transfer(DataScope::All, true);
            }
            SettingsAction::ExportBackup => {
                self.export_backup();
            }
            _ => {
                self.import_backup();
            }
        }
    }

    /// 文本类设置：打开对应的输入页。
    pub(crate) fn handle_settings_text(&mut self, action: SettingsAction) {
        let prefs = self.settings.settings();
        self.text_edit = Some(match action {
            SettingsAction::ConfigUrl => TextSettingState::config_url(&prefs.config_url),
            SettingsAction::UserAgent => TextSettingState::user_agent(self.settings.user_agent()),
            _ => TextSettingState::danmaku_api_url(&prefs.danmaku_api_url),
        });
    }

    /// 字体选择：把目标槽位交给系统文件选择。
    pub(crate) fn handle_settings_font(&mut self, action: SettingsAction) {
        self.pending_font_pick = Some(match action {
            SettingsAction::SubtitleFont => FontSlot::Subtitle,
            _ => FontSlot::Danmaku,
        });
    }

    /// 页面类动作：打开只有浏览、没有输入的子页。
    pub(crate) fn handle_settings_page(&mut self, action: SettingsAction) {
        match action {
            SettingsAction::SubtitleKeys => {
                self.keys = Some(SubtitleKeysState::new(&self.settings.settings()));
                self.screen = Screen::Keys;
            }
            SettingsAction::SubtitleServices => {
                self.subtitle_services = Some(SubtitleServicesState::new(self.settings.settings()));
                self.screen = Screen::SubtitleServices;
            }
            SettingsAction::TranslationServices => {
                self.translation_services =
                    Some(TranslationServicesState::new(self.settings.settings()));
                self.sync_chatgpt_views();
                self.screen = Screen::TranslationServices;
            }
            SettingsAction::Sources => {
                self.open_sources();
            }
            SettingsAction::Plugins => self.open_plugins(),
            SettingsAction::License => {
                self.push_screen(Screen::License);
            }
            SettingsAction::Cast => self.open_cast(),
            _ => {
                self.check_update(true);
            }
        }
    }

    /// 打开投屏页并搜索局域网设备；从播放页进入时返回播放页，从设置页进入回设置页。
    pub(crate) fn open_cast(&mut self) {
        self.push_screen(Screen::Cast);
        self.cast.searching = true;
        self.cast.status.clear();
        self.cast_rx = Some(spawn_cast_search(self.wake.0.clone()));
        self.start_cast_poll();
    }
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn cast_url(&mut self) -> String {
        self.episode_url.clone()
    }

    /// 起一个远端进度轮询；重复调用会替换旧线程。
    pub(crate) fn start_cast_poll(&mut self) {
        let Some(device) = self.cast.active.clone() else {
            return;
        };
        self.cast_poll = Some(spawn_cast_position(device.av_control, self.wake.0.clone()));
    }
}
