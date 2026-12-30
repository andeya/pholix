//! 外部服务：网页遥控、ChatGPT 登录、更新与 DLNA 投屏。
//!
//! 只做「通道 → 状态」的搬运；界面与按键在各自模块处理。

use super::*;

impl AppState {
    /// 按设置起停网页遥控；启动失败回写开关，避免页面显示已开启却连不上。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn sync_remote(&mut self) {
        let enabled = self.settings.settings().remote_enabled;
        if enabled && self.remote.is_none() {
            let (tx, rx) = mpsc::channel();
            let (actions, action_rx) = mpsc::channel();
            let uuid = self.ensure_device_uuid();
            let device = pholix_remote::DeviceInfo::new(
                uuid,
                "Pholix",
                u8::from(cfg!(any(target_os = "android", target_os = "ios"))),
            );
            match pholix_remote::start(
                remote_token(),
                tx,
                actions,
                Arc::clone(&self.remote_status),
                device,
            ) {
                Ok(remote) => {
                    self.settings.set_note(pholix_ui::tf!(
                        "remote.started",
                        ("url", &remote.url()),
                        ("code", &remote.pairing_code())
                    ));
                    self.remote_rx = Some(rx);
                    self.remote_actions = Some(action_rx);
                    self.remote = Some(remote);
                }
                Err(error) => {
                    self.settings.set_remote_enabled(false);
                    self.settings
                        .set_note(pholix_ui::tf!("remote.start_failed", ("error", &error)));
                    save_settings(self.settings.settings());
                    return;
                }
            }
        }
        if let Some(remote) = self.remote.as_ref() {
            remote.set_enabled(enabled);
            if !enabled {
                self.settings.set_note(pholix_ui::t!("remote.closed"));
            }
        }
    }
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn poll_remote(&mut self, _tx: &mut Tx) -> bool {
        false
    }
    /// 同步上传的结果通道。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn poll_sync_send(&mut self) -> bool {
        let Some(rx) = self.sync_send.take() else {
            return false;
        };
        match rx.try_recv() {
            Ok(Ok(())) => {
                self.push_log(pholix_ui::t!("remote.sync_sent"));
                true
            }
            Ok(Err(error)) => {
                self.set_error(pholix_ui::tf!("remote.sync_send_failed", ("error", &error)));
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.sync_send = Some(rx);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.set_error(pholix_ui::t!("remote.sync_send_interrupted"));
                true
            }
        }
    }
    /// 远端回调（截图等）与 REST 动作通道。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn poll_remote_actions(&mut self, tx: &mut Tx) -> bool {
        let mut dirty = false;
        let mut actions = Vec::new();
        if let Some(rx) = self.remote_actions.as_ref() {
            while let Ok(action) = rx.try_recv() {
                actions.push(action);
            }
        }
        for action in actions {
            match action {
                pholix_remote::Action::Screenshot(request) => {
                    self.capture_screenshot(tx, request);
                    dirty = true;
                }
                other => dirty |= self.apply_remote_action(other),
            }
        }
        dirty
    }
    /// 一条遥控命令：先播放控制，再视图开关，最后映射成键盘事件。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn apply_remote_command(
        &mut self,
        command: &pholix_remote::Command,
        tx: &mut Tx,
    ) -> bool {
        if let Some(dirty) = self.remote_playback(command) {
            return dirty;
        }
        if let Some(dirty) = self.remote_view_switch(command) {
            return dirty;
        }
        let Some(key) = remote_nav_key(command).or_else(|| remote_media_key(command)) else {
            return false;
        };
        on_key(
            self,
            &KeyEvent {
                key,
                mods: Default::default(),
            },
            tx,
        )
    }
    /// 播放、跳转、倍速、音量；`None` 表示不是这类命令。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn remote_playback(&mut self, command: &pholix_remote::Command) -> Option<bool> {
        use pholix_remote::Command;
        Some(match command {
            Command::Play => self.with_media(|clip| clip.play()),
            Command::Pause => self.with_media(|clip| clip.pause()),
            Command::Stop => self.with_media(|clip| {
                clip.pause();
                clip.seek(0.0);
            }),
            Command::Replay => self.replay_player(),
            Command::Seek(millis) => self.with_media(|clip| {
                let target = (*millis as f64 / 1000.0).max(0.0);
                clip.seek(
                    clip.duration()
                        .map_or(target, |duration| target.min(duration)),
                );
            }),
            Command::Speed(percent) => self.remote_speed(*percent),
            Command::Volume(percent) => self.remote_volume(*percent),
            _ => return None,
        })
    }
    /// 字幕、弹幕、连播、缩放等开关；`None` 表示不是这类命令。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn remote_view_switch(&mut self, command: &pholix_remote::Command) -> Option<bool> {
        use pholix_remote::Command;
        Some(match command {
            Command::Subtitle(on) => self.set_play_pref(PlayPref::Subtitle, *on),
            Command::Danmaku(on) => self.set_play_pref(PlayPref::Danmaku, *on),
            Command::Repeat(true) => self.set_play_mode(PlayMode::RepeatOne),
            Command::Repeat(false) => {
                if self.play_mode == PlayMode::RepeatOne {
                    self.set_play_mode(PlayMode::Auto)
                } else {
                    false
                }
            }
            Command::ToggleRepeat => {
                let next = if self.play_mode == PlayMode::RepeatOne {
                    PlayMode::Auto
                } else {
                    PlayMode::RepeatOne
                };
                self.set_play_mode(next)
            }
            Command::NextSubtitle => self.cycle_subtitle(),
            Command::NextDanmaku => self.cycle_danmaku(),
            Command::Scale(mode) => {
                if self.scale_mode() == (*mode).min(2) {
                    false
                } else {
                    self.set_scale(*mode);
                    true
                }
            }
            _ => return None,
        })
    }
    /// 把域内倍速命令落地到播放器与设置。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn remote_speed(&mut self, percent: u16) -> bool {
        let Some(clip) = self.media.as_ref() else {
            return false;
        };
        let rate = f32::from(percent) / 100.0;
        clip.set_rate(rate);
        self.play_rate = rate;
        self.settings.set_speed(rate);
        self.record_speed(rate);
        self.persist_play_prefs();
        true
    }
    /// 把字幕/弹幕开关设成指定值；已经是目标值就不算脏。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn set_play_pref(&mut self, pref: PlayPref, on: bool) -> bool {
        let flag = match pref {
            PlayPref::Subtitle => &mut self.subtitle_on,
            PlayPref::Danmaku => &mut self.danmaku_on,
        };
        if *flag == on {
            return false;
        }
        *flag = on;
        self.persist_play_prefs();
        true
    }
    /// 音量同时写设置并落盘，有无播放器都生效。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn remote_volume(&mut self, percent: u8) -> bool {
        self.apply_player_volume(f32::from(percent) / 100.0, false);
        self.settings.set_volume(percent);
        save_settings(self.settings.settings());
        true
    }
    /// 有播放器才执行；没有就返回 `false`（命令仍算已消费）。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn with_media(&self, action: impl FnOnce(&Player)) -> bool {
        let Some(clip) = self.media.as_ref() else {
            return false;
        };
        action(clip);
        true
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn remote_snapshot(&self) -> pholix_remote::Status {
        let (playing, position, duration) = self.media.as_ref().map_or((false, 0.0, 0.0), |clip| {
            (
                clip.is_playing(),
                clip.time(),
                clip.duration().unwrap_or(0.0),
            )
        });
        let screen = format!("{:?}", self.screen);
        let title = if self.player_title.is_empty() {
            screen.clone()
        } else if self.player_artist.is_empty() || self.player_artist == self.player_title {
            self.player_title.clone()
        } else {
            format!("{} · {}", self.player_title, self.player_artist)
        };
        pholix_remote::Status {
            title,
            artist: self.player_artist.clone(),
            screen,
            artwork: self.player_artwork.clone(),
            url: self.episode_url.clone(),
            has_media: self.media.is_some(),
            playing,
            position,
            duration,
            volume: if self.media.is_none() {
                100.0
            } else {
                f64::from(self.player_volume()) * 100.0
            },
            speed: self
                .media
                .as_ref()
                .map_or(1.0, |clip| f64::from(clip.rate())),
            subtitle: self.subtitle_on,
            danmaku: self.danmaku_on,
            repeat_one: self.play_mode == PlayMode::RepeatOne,
            scale: self.settings.scale_mode(),
            subtitle_track: self.subtitle_track_label().unwrap_or_default(),
            danmaku_track: self.danmaku_track_label().unwrap_or_default(),
            logs: self.logs.iter().cloned().collect(),
            media_key: if self.media.is_some() {
                self.media_key.clone()
            } else {
                String::new()
            },
            live: self.player_from_live,
        }
    }
    /// 按偏好起停 DLNA 接收端；启动失败时把开关回写为关闭。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn sync_cast_receive(&mut self) -> bool {
        let enabled = self.settings.settings().cast_receive;
        if !enabled {
            return self.dlna_receive.take().is_some();
        }
        if self.dlna_receive.is_some() {
            return false;
        }
        let renderer = Arc::new(Mutex::new(pholix_dlna::renderer::Renderer::default()));
        let ip = pholix_dlna::host::local_ipv4();
        let bind = std::net::SocketAddr::from(([0, 0, 0, 0], 0));
        let uuid = self.ensure_device_uuid();
        match pholix_dlna::host::start(Arc::clone(&renderer), "Pholix", &uuid, ip, bind) {
            Ok(host) => {
                self.error = None;
                self.dlna_receive = Some(DlnaReceive {
                    host,
                    uri: String::new(),
                });
                true
            }
            Err(error) => {
                self.settings.set_cast_receive(false);
                save_settings(self.settings.settings());
                self.set_error(pholix_ui::tf!(
                    "cast.receive_start_failed",
                    ("error", &error)
                ));
                true
            }
        }
    }
    /// 遥控端发起的带载荷动作：直接起播或带关键词进搜索页。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn apply_remote_action(&mut self, action: pholix_remote::Action) -> bool {
        match action {
            // 截图需要 `Tx::capture_frame`，在 `poll_remote` 里先行分派。
            pholix_remote::Action::Screenshot(_) => false,
            pholix_remote::Action::Push(url) => {
                self.push_log(pholix_ui::tf!("log.remote_push", ("url", &url)));
                self.play_external(&url, pholix_ui::t!("app.push_title"));
                true
            }
            pholix_remote::Action::Search(word) => {
                self.search = Some(SearchState::with_keyword(&word));
                self.screen = Screen::Search;
                self.handle_search_action(SearchAction::Start(word))
            }
            pholix_remote::Action::Danmaku(payload) => self.inject_danmaku(&payload),
            pholix_remote::Action::Refresh(refresh) => self.apply_refresh(refresh),
            pholix_remote::Action::Setting { name, text } => {
                let Some(keys) = self.keys.as_mut() else {
                    return false;
                };
                if !keys.apply_setting(&name, &text) {
                    return false;
                }
                self.push_log(pholix_ui::tf!("log.remote_set_key", ("name", &name)));
                true
            }
            pholix_remote::Action::File(path) => self.apply_remote_file(&path),
            pholix_remote::Action::Cast { history, device } => self.apply_cast(&history, &device),
            pholix_remote::Action::Sync {
                kind,
                force,
                targets,
            } => self.apply_sync(kind, force, &targets),
            pholix_remote::Action::SyncSend {
                kind,
                force,
                device,
            } => self.send_sync(kind, force, &device),
        }
    }
    /// 把 DLNA 控制命令应用到本地播放器，并把实际进度回填给控制点。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn pump_cast_receive(&mut self) -> bool {
        let Some(receive) = self.dlna_receive.as_ref() else {
            return false;
        };
        let renderer = receive.host.renderer();
        let snapshot = read_cast_snapshot(&renderer);
        let previous_uri = receive.uri.clone();
        let mut dirty = self.apply_cast_uri(&snapshot.uri, &previous_uri);
        if !snapshot.uri.is_empty() && self.media.is_some() {
            dirty |= self.mirror_cast_transport(&renderer, &snapshot);
        }
        if let Some(receive) = self.dlna_receive.as_ref() {
            receive.host.notify_events();
        }
        dirty
    }
    /// 远端换了片源：空地址即停止，否则按地址起播。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn apply_cast_uri(&mut self, uri: &str, previous_uri: &str) -> bool {
        if uri == previous_uri {
            return false;
        }
        if let Some(receive) = self.dlna_receive.as_mut() {
            receive.uri = uri.to_owned();
        }
        if uri.is_empty() {
            if let Some(clip) = self.media.as_ref() {
                clip.pause();
            }
        } else {
            self.play_external(uri, pholix_ui::t!("app.dlna_title"));
        }
        true
    }
    /// 本机播放器跟随远端：播放态、进度、音量与总时长双向同步。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn mirror_cast_transport(
        &mut self,
        renderer: &std::sync::Arc<std::sync::Mutex<pholix_dlna::renderer::Renderer>>,
        snapshot: &CastSnapshot,
    ) -> bool {
        if self.media.is_none() {
            return false;
        }
        let mut dirty = false;
        if let Some(clip) = self.media.as_ref() {
            dirty |= mirror_play_state(clip, snapshot.transport);
            if snapshot.position.abs_diff(clip.time().max(0.0) as u64) > 2 {
                clip.seek(snapshot.position as f64);
                dirty = true;
            }
        }
        if (self.player_volume() - f32::from(snapshot.volume) / 100.0).abs() > f32::EPSILON {
            self.apply_player_volume(f32::from(snapshot.volume) / 100.0, false);
            dirty = true;
        }
        if self.player_muted() != snapshot.muted {
            self.set_player_muted(snapshot.muted);
            dirty = true;
        }
        let (actual, duration) = self.media.as_ref().map_or((0.0, 0), |clip| {
            (clip.time(), clip.duration().map_or(0, |value| value as u64))
        });
        let mut renderer = renderer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        renderer.set_duration(snapshot.duration.max(duration));
        renderer.set_position(actual.max(0.0) as u64);
        let local_volume = (self.player_volume() * 100.0).round().clamp(0.0, 100.0) as u8;
        if renderer.volume() != local_volume {
            let _ = renderer.apply(&pholix_dlna::renderer::Command::SetVolume(local_volume));
        }
        let local_muted = self.player_muted();
        if renderer.muted() != local_muted {
            let _ = renderer.apply(&pholix_dlna::renderer::Command::SetMute(local_muted));
        }
        let Some(clip) = self.media.as_ref() else {
            return dirty;
        };
        let next = cast_transport_state(clip, snapshot.transport);
        if renderer.transport() != next {
            let _ = renderer.apply(&cast_transport_command(next));
        }
        dirty
    }
    /// 处理 ChatGPT 账号线程事件：打开浏览器、登录结果与退出吊销结果。
    pub(crate) fn poll_chatgpt(&mut self, tx: &mut Tx) -> bool {
        let mut dirty = self.poll_pending_external_url(tx);
        loop {
            let next = self.chatgpt_rx.as_ref().map(Receiver::try_recv);
            let Some(next) = next else {
                break;
            };
            match next {
                Ok(event) => {
                    dirty |= self.apply_chatgpt_event(event, tx);
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.chatgpt_rx = None;
                    dirty = true;
                    break;
                }
            }
        }
        dirty
    }
    /// 待打开的外部地址（登录成功后的跳转）。
    pub(crate) fn poll_pending_external_url(&mut self, tx: &mut Tx) -> bool {
        let Some(url) = self.pending_external_url.take() else {
            return false;
        };
        if let Err(error) = tx.open_url(&url)
            && let Some(page) = self.chatgpt_page.as_mut()
        {
            page.set_note(pholix_ui::tf!("app.open_browser_failed", ("error", &error)));
        }
        true
    }
    /// 一条账号事件：可能带着新登录信息，也可能是撤销结果。
    pub(crate) fn apply_chatgpt_event(&mut self, event: ChatGptEvent, tx: &mut Tx) -> bool {
        match event {
            ChatGptEvent::Url(url) => {
                if let Err(error) = tx.open_url(&url) {
                    self.cancel_chatgpt_sign_in();
                    if let Some(page) = self.chatgpt_page.as_mut() {
                        page.set_note(pholix_ui::tf!("app.open_browser_failed", ("error", &error)));
                    }
                }
                true
            }
            ChatGptEvent::Done { account, result } => {
                self.finish_chatgpt_sign_in(account, result);
                true
            }
            ChatGptEvent::Revoked(revoked) => {
                self.finish_chatgpt_revoke(revoked);
                true
            }
        }
    }
    /// 登录结束：落盘账号、刷新各视图并给出结果提示。
    pub(crate) fn finish_chatgpt_sign_in(
        &mut self,
        account: pholix_subtitle::translate::chatgpt::AccountState,
        result: Result<(), String>,
    ) {
        self.chatgpt_rx = None;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.chatgpt_cancel = None;
        }
        self.chatgpt_account = account;
        save_chatgpt_account(&self.chatgpt_account);
        self.sync_chatgpt_views();
        let label = chatgpt_active_label(&self.chatgpt_account);
        if let Some(page) = self.chatgpt_page.as_mut() {
            page.set_signing_in(false);
            page.set_note(match result {
                Ok(()) => pholix_ui::tf!(
                    "chatgpt.signed_in",
                    ("account", &label.unwrap_or_else(|| "ChatGPT".to_owned()))
                ),
                Err(message) => message,
            });
        }
    }
    /// 撤销结束：按是否真的撤销成功给出提示。
    pub(crate) fn finish_chatgpt_revoke(&mut self, revoked: bool) {
        self.chatgpt_rx = None;
        if let Some(page) = self.chatgpt_page.as_mut() {
            page.set_signing_out(false);
            page.set_note(
                if revoked {
                    pholix_ui::t!("chatgpt.signed_out")
                } else {
                    pholix_ui::t!("chatgpt.signed_out_revoke_failed")
                }
                .to_owned(),
            );
        }
    }
    /// 检查软件更新；`manual` 为真时立刻进入更新页展示检查结果。
    pub(crate) fn check_update(&mut self, manual: bool) -> bool {
        if matches!(
            self.update.stage,
            UpdateStage::Checking | UpdateStage::Downloading
        ) {
            return false;
        }
        self.update.manual = manual;
        self.update.dismissed = false;
        self.update.stage = UpdateStage::Checking;
        self.update.release = None;
        self.update.path = None;
        self.update.cancel = None;
        self.update.progress = (0, 0);
        self.update.note.clear();
        if manual {
            self.update_back = self.screen;
            self.screen = Screen::Update;
        }
        let repo = update_repo();
        let asset = update_asset();
        let version = env!("CARGO_PKG_VERSION").to_owned();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (tx, rx) = mpsc::channel();
            self.update.rx = Some(rx);
            let wake = self.wake.0.clone();
            std::thread::spawn(move || {
                let result =
                    pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
                        .map_err(|error| error.to_string())
                        .and_then(|client| {
                            pholix_platform::update::check_releases(
                                &client, &repo, &version, &asset, true,
                            )
                            .map_err(|error| error.to_string())
                        });
                let _ = tx.send(UpdateEvent::Checked(result));
                if let Some(wake) = wake {
                    wake();
                }
            });
            true
        }
        #[cfg(target_arch = "wasm32")]
        {
            let result =
                pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
                    .map_err(|error| error.to_string())
                    .and_then(|client| {
                        pholix_platform::update::check_releases(
                            &client, &repo, &version, &asset, true,
                        )
                        .map_err(|error| error.to_string())
                    });
            self.apply_update_event(UpdateEvent::Checked(result))
        }
    }
    /// 应用更新线程事件；返回状态是否变化。
    pub(crate) fn apply_update_event(&mut self, event: UpdateEvent) -> bool {
        match event {
            UpdateEvent::Checked(Ok(Some(release))) => {
                self.update.release = Some(release);
                self.update.stage = UpdateStage::Available;
                self.update.note.clear();
                if !self.update.dismissed {
                    self.open_update_page_view();
                }
                true
            }
            UpdateEvent::Checked(Ok(None)) => {
                self.update.stage = UpdateStage::UpToDate;
                self.update.note.clear();
                let manual = self.update.manual;
                if manual {
                    self.open_update_page_view();
                }
                manual
            }
            UpdateEvent::Checked(Err(error)) => {
                self.update.stage = UpdateStage::Failed;
                self.update.note = pholix_ui::tf!("update.check_failed", ("error", &error));
                if self.update.manual {
                    self.open_update_page_view();
                } else {
                    let note = self.update.note.clone();
                    self.push_log(note);
                }
                true
            }
            #[cfg(not(target_arch = "wasm32"))]
            UpdateEvent::Progress(done, total) => {
                if self.update.stage != UpdateStage::Downloading {
                    return false;
                }
                self.update.progress = (done, total);
                true
            }
            UpdateEvent::Downloaded(Ok(path)) => {
                self.update.path = Some(path);
                self.update.stage = UpdateStage::Ready;
                self.update.cancel = None;
                self.announce_update_ready();
                true
            }
            UpdateEvent::Downloaded(Err(error)) => {
                self.update.stage = UpdateStage::Failed;
                self.update.cancel = None;
                self.update.note = pholix_ui::tf!("update.download_failed", ("error", &error));
                true
            }
        }
    }
    /// 需要让用户看到更新页时切过去，并记住返回的页面。
    pub(crate) fn open_update_page_view(&mut self) {
        if self.screen == Screen::Update {
            return;
        }
        self.update_back = self.screen;
        self.screen = Screen::Update;
    }
    /// 下载完成后：进度补满并弹系统通知。
    pub(crate) fn announce_update_ready(&mut self) {
        let Some(release) = self.update.release.as_ref() else {
            return;
        };
        self.update.progress = (release.package.size, release.package.size);
        if !pholix_platform::update::notifications_available() {
            return;
        }
        pholix_platform::update::notify_update(
            pholix_ui::t!("update.notify_title"),
            &pholix_ui::tf!("update.notify_body", ("version", &release.package.version)),
        );
    }
    /// 收下更新线程事件；返回状态是否变化。
    pub(crate) fn poll_update(&mut self) -> bool {
        let Some(rx) = self.update.rx.take() else {
            return false;
        };
        let mut events = Vec::new();
        let mut disconnected = false;
        loop {
            match rx.try_recv() {
                Ok(event) => events.push(event),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }
        if !disconnected {
            self.update.rx = Some(rx);
        }
        let mut dirty = false;
        for event in events {
            dirty |= self.apply_update_event(event);
        }
        if disconnected
            && matches!(
                self.update.stage,
                UpdateStage::Checking | UpdateStage::Downloading
            )
        {
            let error = pholix_ui::t!("update.thread_exited").to_owned();
            let event = if self.update.stage == UpdateStage::Downloading {
                UpdateEvent::Downloaded(Err(error))
            } else {
                UpdateEvent::Checked(Err(error))
            };
            dirty |= self.apply_update_event(event);
        }
        dirty
    }
    /// 启动更新包下载（原生端）；Web 直接打开发布页。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn start_update_download(&mut self) -> bool {
        let Some(release) = self.update.release.clone() else {
            return false;
        };
        if self.update.stage == UpdateStage::Downloading {
            return false;
        }
        self.update.stage = UpdateStage::Downloading;
        self.update.progress = (0, 0);
        self.update.path = None;
        self.update.note.clear();
        let cancel = Arc::new(AtomicBool::new(false));
        self.update.cancel = Some(Arc::clone(&cancel));
        let (tx, rx) = mpsc::channel();
        self.update.rx = Some(rx);
        let wake = self.wake.0.clone();
        let dir = update_dir();
        std::thread::spawn(move || {
            let result =
                pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
                    .map_err(|error| error.to_string())
                    .and_then(|client| {
                        let progress = tx.clone();
                        pholix_platform::update::download_package(
                            &client,
                            &release.package,
                            &dir,
                            |done, total| {
                                let _ = progress.send(UpdateEvent::Progress(done, total));
                            },
                            &cancel,
                        )
                        .map_err(|error| error.to_string())
                    });
            let _ = tx.send(UpdateEvent::Downloaded(result));
            if let Some(wake) = wake {
                wake();
            }
        });
        true
    }
    /// 更新页主按钮：下载、安装或重试。
    pub(crate) fn update_confirm(&mut self, tx: &mut Tx) -> bool {
        match self.update.stage {
            UpdateStage::Available => self.start_update_action(tx),
            UpdateStage::Ready => self.install_update(tx),
            UpdateStage::Failed => self.check_update(self.update.manual),
            _ => false,
        }
    }
    /// 有新版时的主操作：原生直接下载，Web 端打开发布页。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn start_update_action(&mut self, _tx: &mut Tx) -> bool {
        self.start_update_download()
    }
    /// Web 端：优先打开发布页，失败则记在更新说明里。
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn open_update_page(&mut self, tx: &mut Tx) -> bool {
        let Some(release) = self.update.release.as_ref() else {
            return false;
        };
        let url = if release.page_url.is_empty() {
            release.package.url.clone()
        } else {
            release.page_url.clone()
        };
        if let Err(error) = tx.open_url(&url) {
            self.update.stage = UpdateStage::Failed;
            self.update.note =
                pholix_ui::tf!("app.open_browser_failed", ("error", &format!("{error}")));
        }
        true
    }
    /// 安装已下载的包；安装动作失败时退回浏览器打开。
    pub(crate) fn install_update(&mut self, tx: &mut Tx) -> bool {
        let page = self
            .update
            .release
            .as_ref()
            .map_or_else(String::new, |release| release.page_url.clone());
        let download = self
            .update
            .release
            .as_ref()
            .map_or_else(String::new, |release| release.package.url.clone());
        let action = pholix_platform::update::install_action(self.update.path.as_deref(), &page);
        let url = install_url(&action, &page, &download);
        if let Err(error) = run_install(&action, &url, tx) {
            self.update.note = match tx.open_url(&url) {
                Ok(()) => pholix_ui::tf!("app.open_link_failed", ("error", &error)),
                Err(url_error) => {
                    pholix_ui::tf!(
                        "app.open_browser_failed",
                        ("error", &format!("{url_error}"))
                    )
                }
            };
        }
        true
    }
    /// 取消下载或关闭更新页。
    pub(crate) fn update_cancel(&mut self) -> bool {
        if self.update.stage == UpdateStage::Downloading {
            if let Some(cancel) = self.update.cancel.take() {
                cancel.store(true, Ordering::Relaxed);
            }
            self.update.rx = None;
            self.update.stage = UpdateStage::Available;
            self.update.note = pholix_ui::t!("update.cancelled").to_owned();
            true
        } else {
            self.close_update()
        }
    }
    /// 投屏页选中设备并发送当前剧集。
    pub(crate) fn cast_selected(&mut self) -> bool {
        let Some(device) = self
            .cast
            .cursor
            .selected()
            .and_then(|index| self.cast.devices.get(index))
            .cloned()
        else {
            return false;
        };
        if self.episode_url.is_empty() {
            self.cast.status = pholix_ui::t!("cast.no_episode").to_owned();
            return true;
        }
        if self.cast.searching {
            return false;
        }
        let uri = self.cast_url();
        self.cast.searching = true;
        self.cast.status = pholix_ui::tf!("cast.connecting_to", ("name", &device.name));
        let title = if self.player_artist.is_empty() {
            self.player_title.clone()
        } else {
            format!("{} {}", self.player_title, self.player_artist)
        };
        self.cast_rx = Some(spawn_cast(device, uri, title, self.wake.0.clone()));
        true
    }
    /// 投屏地址：优先走本地媒体代理，让渲染器继承请求头。
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn cast_url(&mut self) -> String {
        if self.cast_proxy.is_none() {
            match pholix_dlna::media::MediaProxy::start() {
                Ok(proxy) => self.cast_proxy = Some(proxy),
                Err(error) => {
                    self.cast.status = pholix_ui::tf!("cast.proxy_failed", ("error", &error));
                }
            }
        }
        match &self.cast_proxy {
            Some(proxy) => proxy.publish(&self.episode_url, &self.media_headers),
            None => self.episode_url.clone(),
        }
    }
    /// 调整投屏音量；设备没有 RenderingControl 时只提示。
    pub(crate) fn cast_volume(&mut self, delta: i16) -> bool {
        let Some(device) = self.cast.active.clone() else {
            return false;
        };
        let Some(control) = device.rendering_control.clone() else {
            self.cast.status = pholix_ui::t!("cast.no_volume_control").to_owned();
            return true;
        };
        let target = (i16::from(self.cast.volume) + delta).clamp(0, 100) as u8;
        self.cast.volume = target;
        self.cast.muted = target == 0;
        self.cast.searching = true;
        self.cast.status = pholix_ui::tf!("cast.setting_volume", ("volume", &target));
        self.cast_rx = Some(spawn_cast_volume(control, target, self.wake.0.clone()));
        true
    }
    /// 投屏静音开关；恢复时回到静音前的音量。
    pub(crate) fn cast_mute(&mut self) -> bool {
        let Some(device) = self.cast.active.clone() else {
            return false;
        };
        let Some(control) = device.rendering_control.clone() else {
            self.cast.status = pholix_ui::t!("cast.no_volume_control").to_owned();
            return true;
        };
        let target = if self.cast.muted || self.cast.volume == 0 {
            self.cast.volume_before_mute.max(10)
        } else {
            self.cast.volume_before_mute = self.cast.volume;
            0
        };
        self.cast.volume = target;
        self.cast.muted = target == 0;
        self.cast.searching = true;
        self.cast.status = if target == 0 {
            pholix_ui::t!("cast.muting").to_owned()
        } else {
            pholix_ui::tf!("cast.unmuting", ("volume", &target))
        };
        self.cast_rx = Some(spawn_cast_volume(control, target, self.wake.0.clone()));
        true
    }
    /// 按本地播放位置相对跳转投屏进度。
    pub(crate) fn cast_seek(&mut self, delta: i64) -> bool {
        let Some(device) = self.cast.active.clone() else {
            return false;
        };
        let current = if self.cast.duration > 0 {
            f64::from(u32::try_from(self.cast.position).unwrap_or(u32::MAX))
        } else {
            self.media.as_ref().map_or(0.0, |clip| clip.time())
        };
        let target = (current + delta as f64).max(0.0) as u64;
        self.cast.position = if self.cast.duration > 0 {
            target.min(self.cast.duration)
        } else {
            target
        };
        self.cast.searching = true;
        self.cast.status = pholix_ui::tf!("cast.seeking", ("time", &format_seconds(target as i64)));
        self.cast_rx = Some(spawn_cast_seek(
            device.av_control,
            target,
            self.wake.0.clone(),
        ));
        true
    }
    /// 停止投屏。
    pub(crate) fn cast_stop(&mut self) -> bool {
        let Some(device) = self.cast.active.clone() else {
            return false;
        };
        self.cast.searching = true;
        self.cast.status = pholix_ui::t!("cast.stopping").to_owned();
        self.cast_poll = None;
        self.cast.active = None;
        self.cast.position = 0;
        self.cast.duration = 0;
        self.cast_rx = Some(spawn_cast_stop(device.av_control, self.wake.0.clone()));
        true
    }
}
