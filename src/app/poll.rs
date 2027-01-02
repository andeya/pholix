//! 每帧的后台通道轮询：把异步结果并入 `AppState`，返回是否有状态变化。
//!
//! 入口 `poll` 按顺序串接各段，保持原有先后依赖。

use super::*;

pub(super) fn poll(state: &mut AppState, now: f64, tx: &mut Tx) -> bool {
    // 单帧轮询出错不能把宿主进程带走：Android JNI 入口与桌面事件循环都没有兜底。
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| poll_frame(state, now, tx))) {
        Ok(dirty) => dirty,
        Err(payload) => {
            let message = panic_message(payload.as_ref());
            eprintln!("pholix: poll panicked: {message}");
            state.push_log(pholix_ui::tf!("log.poll_panic", ("message", &message)));
            state.error = Some(pholix_ui::t!("app.error_hint").to_owned());
            true
        }
    }
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".to_owned())
}

/// 画中画状态对齐：Android 浮窗进出由系统/Activity 决定，这里把系统状态同步进应用。
fn poll_picture_in_picture(state: &mut AppState) -> bool {
    if !pholix_platform::pip::supported() {
        return false;
    }
    let active = pholix_platform::pip::is_active();
    if state.player_in_pip == active {
        return false;
    }
    state.player_in_pip = active;
    if !active {
        // 退出浮窗回到播放页：重新亮出控制栏。
        state.note_player_interaction();
    }
    true
}

fn poll_frame(state: &mut AppState, now: f64, tx: &mut Tx) -> bool {
    let mut dirty = poll_front(state, tx);
    dirty |= poll_library_undo(state);
    dirty |= poll_data_transfer(state, tx);
    dirty |= poll_picture_in_picture(state);
    dirty |= state.tick_player_overlays(now);
    dirty |= state.poll_skip_silence();
    // 用户在播放器里调过亮度后，系统自动亮度只允许把画面调得更亮，不允许压低。
    // 这里只在系统值变化时重写一次窗口亮度，避免每帧过 JNI。
    if state.player_brightness_overridden
        && let Some(system) = pholix_platform::system::screen_brightness()
        && state.last_system_brightness != Some(system)
    {
        state.last_system_brightness = Some(system);
        dirty |= state.follow_system_brightness(system);
    }
    // app 不跟随系统旋转：启动时宿主 Activity 可能还没就绪，锁定会失败，
    // 这里每帧重试到成功为止；成功后不再打扰平台。
    #[cfg(target_os = "android")]
    if !state.orientation_locked
        && let Some(landscape) = state.app_landscape
        && pholix_platform::orientation::set_landscape(Some(landscape)).is_ok()
    {
        state.orientation_locked = true;
    }
    // 选集/线路浮层仍属播放页上下文：它盖在播放页之上，不该因此退出全屏
    // （否则横屏点「选集」会被强制转回竖屏，那是用户最不能接受的一种「跳」）。
    if !matches!(state.screen, Screen::Player | Screen::Picker) {
        if state.player_fullscreen {
            state.player_fullscreen = false;
            state.player_dock_hover = false;
            tx.set_full_screen(false);
            dirty = true;
        }
        dirty |= state.reset_player_overlays(tx);
    }
    dirty |= poll_services(state, tx);
    dirty |= poll_web_page(state);
    dirty |= poll_page_actions(state);
    dirty |= state.poll_search_stream();
    dirty |= poll_search_words(state);
    dirty |= poll_cast_channels(state);
    dirty |= poll_epg_channels(state);
    dirty |= poll_covers(state);
    dirty |= poll_subtitles(state, now);
    dirty |= poll_danmaku(state);
    dirty |= poll_voice_subtitle(state);
    dirty |= poll_page_load(state);
    dirty |= poll_sniff(state);
    dirty |= state.refresh_player_controls(now);
    dirty |= poll_tick(state, now);
    dirty |= poll_playback(state, now, tx);
    dirty |= poll_media_session(state, now);
    dirty |= poll_live_wait(state);
    dirty
}
/// 设置页请求的数据导入导出：拿到 `Tx` 后弹出保存/选择文件对话框。
fn poll_data_transfer(state: &mut AppState, tx: &mut Tx) -> bool {
    let Some(pending) = state.pending_data_transfer.take() else {
        return false;
    };
    state.start_data_transfer(pending, tx);
    true
}
/// 删除后的撤销提示超过保留时长就清掉，避免过期的「撤销」按钮被误点。
fn poll_library_undo(state: &mut AppState) -> bool {
    let now = now_millis();
    let mut dirty = false;
    if let Some(history) = state.history_state.as_mut()
        && history
            .undo
            .as_ref()
            .is_some_and(|undo| now.saturating_sub(undo.at_ms) >= LIBRARY_UNDO_MS)
    {
        history.undo = None;
        dirty = true;
    }
    if let Some(favorites) = state.favorites_state.as_mut()
        && favorites
            .undo
            .as_ref()
            .is_some_and(|undo| now.saturating_sub(undo.at_ms) >= LIBRARY_UNDO_MS)
    {
        favorites.undo = None;
        dirty = true;
    }
    dirty
}
/// 每帧先处理外部起播请求、点击队列与字体注册；它们是用户动作的直接后果。
fn poll_front(state: &mut AppState, tx: &mut Tx) -> bool {
    let mut dirty = poll_external_play(state, tx);
    dirty |= poll_taps(state, tx);
    dirty |= poll_fonts(state, tx);
    dirty
}
/// 插件要求「用系统播放器打开」时的一次交接。
fn poll_external_play(state: &mut AppState, tx: &mut Tx) -> bool {
    let Some(url) = state.pending_external_play.take() else {
        return false;
    };
    let result = match pholix_platform::open_external(&url) {
        Ok(()) => Ok(()),
        Err(_) => tx.open_url(&url).map_err(|error| format!("{error}")),
    };
    match result {
        Ok(()) => state.push_log(pholix_ui::tf!("app.external_handoff", ("url", &url))),
        Err(error) => state.set_error(pholix_ui::tf!("app.open_link_failed", ("error", &error))),
    }
    true
}
fn poll_taps(state: &mut AppState, tx: &mut Tx) -> bool {
    let mut dirty = false;
    for tap in state.taps.drain() {
        dirty |= poll_tap(state, tap, tx);
    }
    dirty
}
/// 一条点击：屏幕专属的处理先于通用 `apply_tap`。
fn poll_tap(state: &mut AppState, tap: pholix_ui::Tap, tx: &mut Tx) -> bool {
    match (state.screen, tap) {
        (Screen::Web, pholix_ui::Tap::WebExternal) => state.open_external_web(tx),
        (Screen::Update, pholix_ui::Tap::UpdateConfirm) => state.update_confirm(tx),
        (Screen::Update, pholix_ui::Tap::UpdateCancel) => state.update_cancel(),
        (Screen::Player, pholix_ui::Tap::PlayerRotate) => state.rotate_player(tx),
        (Screen::Player, pholix_ui::Tap::PlayerLock) => state.toggle_player_lock(tx),
        (Screen::Dialog, pholix_ui::Tap::DialogCopy) => {
            if let Some(dialog) = state.dialog.as_mut() {
                dialog.copy_message(tx);
            }
            false
        }
        (_, pholix_ui::Tap::PlayerLocalSubtitle) => {
            state.pick_local_subtitle(tx);
            false
        }
        (_, pholix_ui::Tap::PlayerSubtitleExport) => {
            state.export_subtitle(tx);
            false
        }
        (_, pholix_ui::Tap::PasteConfig) => state.paste_config_url(tx),
        (_, pholix_ui::Tap::PlayerShare) => {
            state.share_playback(tx);
            false
        }
        _ => state.apply_tap(tap),
    }
}
/// 字幕/弹幕字体与系统字体选择。
fn poll_fonts(state: &mut AppState, tx: &mut Tx) -> bool {
    let mut dirty = false;
    if let Some(bytes) = state.pending_subtitle_font.take() {
        dirty |= register_font(state, tx, bytes, FontTarget::Subtitle);
    }
    if let Some(bytes) = state.pending_danmaku_font.take() {
        dirty |= register_font(state, tx, bytes, FontTarget::Danmaku);
    }
    if let Some(slot) = state.pending_font_pick.take() {
        state.pick_external_font(slot, tx);
        dirty = true;
    }
    dirty
}
/// 字体注册到指定目标；注册失败只记一条日志。
fn register_font(state: &mut AppState, tx: &mut Tx, bytes: Vec<u8>, target: FontTarget) -> bool {
    let families = tx.add_font(bytes);
    match families.first().cloned() {
        Some(family) => match target {
            FontTarget::Subtitle => state.subtitle_font_family = Some(family),
            FontTarget::Danmaku => state.danmaku_font_family = Some(family),
        },
        None => state.push_log(match target {
            FontTarget::Subtitle => pholix_ui::t!("font.register_failed_subtitle"),
            FontTarget::Danmaku => pholix_ui::t!("font.register_failed_danmaku"),
        }),
    }
    true
}
/// 字体注册的目标槽位。
#[derive(Clone, Copy)]
enum FontTarget {
    Subtitle,
    Danmaku,
}
/// 后台服务通道：远端、EPG、站点选择、快捷键、翻译、ChatGPT、更新、投屏、网页、弹窗。
fn poll_services(state: &mut AppState, tx: &mut Tx) -> bool {
    let mut dirty = false;
    dirty |= state.poll_remote(tx);
    dirty |= state.poll_epg_state();
    dirty |= state.poll_live();
    dirty |= state.poll_depot();
    dirty |= state.poll_default_source();
    dirty |= state.poll_home_feed();
    dirty |= state.poll_keys();
    dirty |= state.poll_translation_models();
    dirty |= state.poll_translation_probe();
    dirty |= state.poll_translation_sort();
    dirty |= state.poll_translation_edit();
    dirty |= state.poll_chatgpt(tx);
    dirty |= state.poll_update();
    dirty |= state.poll_text_edit();
    dirty |= state.pump_cast_receive();
    dirty |= state.poll_web();
    dirty |= state.poll_spider_play();
    dirty |= state.poll_dialog();
    dirty |= state.poll_source_fallback();
    dirty
}
fn poll_web_page(state: &mut AppState) -> bool {
    let mut dirty = false;
    #[cfg(any(
        target_os = "macos",
        target_os = "windows",
        target_os = "linux",
        target_os = "ios",
        target_os = "android"
    ))]
    if let Some((jxs, url)) = state
        .web_parse_probe
        .take()
        .filter(|_| !pholix_js::proxy_local_base().is_empty())
    {
        state.start_web_parse(&jxs, &url, &VodResult::default());
        dirty = true;
    }
    dirty |= state.poll_web_session();
    dirty |= state.poll_web_parse();
    if state.screen != Screen::Player && state.web_parse.is_some() {
        state.close_web_parse();
        dirty = true;
    }
    dirty
}
/// 搜索页与弹幕搜索页把选中项动作交回状态机执行。
fn poll_page_actions(state: &mut AppState) -> bool {
    let mut dirty = false;
    if let Some(action) = state.search.as_mut().and_then(SearchState::take_action) {
        dirty |= state.handle_search_action(action);
    }
    let action = state
        .danmaku_search_page
        .as_mut()
        .and_then(DanmakuSearchState::take_action);
    if let Some(action) = action {
        dirty |= state.handle_danmaku_search_action(action);
    }
    dirty
}
/// 搜索页热词/联想词：关键词变化时拉取；旧查询的结果到达后按当前关键词丢弃。
fn poll_search_words(state: &mut AppState) -> bool {
    let mut dirty = false;
    if let Some(rx) = state.search_words_rx.take() {
        match rx.try_recv() {
            Ok(Ok(words)) => {
                let query = state.search_word_query.clone().unwrap_or_default();
                if query.is_empty() && !words.is_empty() {
                    let mut settings = state.settings.settings();
                    settings.hot_words = words.clone();
                    state.settings.replace_settings(settings.clone());
                    save_settings(settings);
                    dirty = true;
                }
                if state.screen == Screen::Search {
                    let current = state
                        .search
                        .as_ref()
                        .map(|search| search.keyword().to_owned())
                        .unwrap_or_default();
                    if current == query
                        && let Some(search) = state.search.as_mut()
                    {
                        search.set_words(words, !query.is_empty());
                        dirty = true;
                    }
                }
            }
            Ok(Err(_)) => {}
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                state.search_words_rx = Some(rx);
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
        }
    }
    if state.screen != Screen::Search {
        return dirty;
    }
    let Some(search) = state.search.as_ref() else {
        return dirty;
    };
    let keyword = search.keyword().to_owned();
    if state.search_word_query.as_deref() == Some(keyword.as_str()) {
        return dirty;
    }
    state.search_word_query = Some(keyword.clone());
    let cached = state.settings.settings().hot_words;
    if let Some(search) = state.search.as_mut() {
        if keyword.is_empty() {
            search.set_words(cached, false);
        } else {
            search.set_words(Vec::new(), true);
        }
    }
    dirty = true;
    state.search_words_rx = None;
    let request = if keyword.is_empty() {
        catalog::search_words(
            catalog::hot_words_url(),
            catalog::hot_words_headers(),
            state.wake.0.clone(),
        )
    } else {
        catalog::search_words(
            catalog::suggest_words_url(&keyword),
            std::collections::BTreeMap::new(),
            state.wake.0.clone(),
        )
    };
    if let Some(rx) = request {
        state.search_words_rx = Some(rx);
    }
    dirty
}
/// 音轨翻译结果到达：写入字幕行并让播放页重绘字幕层。
fn poll_voice_subtitle(state: &mut AppState) -> bool {
    state.voice.take_result().is_some()
}
fn poll_cast_channels(state: &mut AppState) -> bool {
    let mut dirty = false;
    if let Some(rx) = state.cast_rx.take() {
        match rx.try_recv() {
            Ok(msg) => {
                let started = matches!(msg, CastMsg::Started(_));
                state.cast.apply(msg);
                if started {
                    state.start_cast_poll();
                }
                dirty = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => state.cast_rx = Some(rx),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                state.cast.searching = false;
                dirty = true;
            }
        }
    }
    if let Some(rx) = state.cast_poll.take() {
        match rx.try_recv() {
            Ok(msg) => {
                state.cast.apply(msg);
                dirty = true;
                state.cast_poll = Some(rx);
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => state.cast_poll = Some(rx),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
        }
    }
    dirty
}
fn poll_epg_channels(state: &mut AppState) -> bool {
    let mut dirty = false;
    if let Some(rx) = state.epg_pending.take() {
        match rx.try_recv() {
            Ok(epg) => {
                state.epg = epg;
                state.refresh_epg_labels();
                dirty = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => state.epg_pending = Some(rx),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => dirty = true,
        }
    }
    dirty
}
/// 封面按槽位流水线：取回一张就填槽并启动下一张。
fn poll_covers(state: &mut AppState) -> bool {
    let mut dirty = false;
    let pending = std::mem::take(&mut state.cover_pending);
    for (epoch, slot, rx) in pending {
        match rx.try_recv() {
            Ok(Ok(bytes)) => {
                if epoch == state.cover_epoch && state.set_cover(slot, bytes) {
                    dirty = true;
                }
            }
            Ok(Err(_)) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                state.cover_pending.push((epoch, slot, rx));
            }
        }
    }
    state.start_next_cover();
    dirty
}
fn poll_subtitles(state: &mut AppState, now: f64) -> bool {
    let mut dirty = false;
    if let Some(rx) = state.subtitle_pending.take() {
        match rx.try_recv() {
            Ok(payload) => dirty |= state.apply_subtitle_payload(payload),
            Err(std::sync::mpsc::TryRecvError::Empty) => state.subtitle_pending = Some(rx),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                state.cancel_translation_task();
                dirty = true;
            }
        }
    }
    dirty |= state.poll_translation_progress();
    state.poll_playback_report(now);
    if let Some(rx) = state.subtitle_search.take() {
        match rx.try_recv() {
            Ok(Ok((subs, more))) => {
                state.subtitle_more = more;
                state.accept_online_subtitles(subs);
                dirty = true;
            }
            Ok(Err(message)) => {
                state.subtitle_note = message;
                dirty = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => state.subtitle_search = Some(rx),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                state.subtitle_note = pholix_ui::t!("subtitle.err_search_cancelled").to_owned();
                dirty = true;
            }
        }
    }
    dirty
}
fn poll_danmaku(state: &mut AppState) -> bool {
    let mut dirty = poll_danmaku_retrieve(state);
    dirty |= poll_danmaku_search(state);
    dirty |= poll_danmaku_manual(state);
    dirty |= poll_danmaku_stream(state);
    dirty
}
/// 插件拉回的弹幕：按设置重算轨道后再替换当前列表。
fn poll_danmaku_retrieve(state: &mut AppState) -> bool {
    let mut dirty = false;
    if let Some(rx) = state.danmaku_pending.take() {
        match rx.try_recv() {
            Ok(entries) => {
                state.danmaku_lanes =
                    danmaku_lane_plan(&entries, f64::from(state.settings.danmaku_seconds()));
                state.danmaku = entries;
                dirty = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => state.danmaku_pending = Some(rx),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => dirty = true,
        }
    }
    dirty
}
fn poll_danmaku_search(state: &mut AppState) -> bool {
    let mut dirty = false;
    if let Some(rx) = state.danmaku_search.take() {
        match rx.try_recv() {
            Ok(result) => {
                state.apply_danmaku_search(result);
                dirty = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => state.danmaku_search = Some(rx),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                state.danmaku_search_key = None;
                dirty = true;
            }
        }
    }
    dirty
}
fn poll_danmaku_manual(state: &mut AppState) -> bool {
    let mut dirty = false;
    if let Some(rx) = state.danmaku_manual.take() {
        match rx.try_recv() {
            Ok(result) => {
                if state.screen == Screen::DanmakuSearch {
                    if let Some(page) = state.danmaku_search_page.as_mut() {
                        match result {
                            Ok(items) => page.set_results(items),
                            Err(message) => page.set_error(&message),
                        }
                    }
                    dirty = true;
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => state.danmaku_manual = Some(rx),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                if state.screen == Screen::DanmakuSearch {
                    if let Some(page) = state.danmaku_search_page.as_mut() {
                        page.set_error(pholix_ui::t!("danmaku_search.cancelled"));
                    }
                    dirty = true;
                }
            }
        }
    }
    dirty
}
/// 弹幕流：一次取空队列，时间戳对齐当前播放位置，超量时丢最旧。
fn poll_danmaku_stream(state: &mut AppState) -> bool {
    let mut dirty = false;
    if let Some(rx) = state.danmaku_stream.take() {
        let now = state.media.as_ref().map_or(0.0, Player::time);
        let mut incoming = Vec::new();
        let mut closed = false;
        loop {
            match rx.try_recv() {
                Ok(entries) => incoming.extend(entries),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    closed = true;
                    break;
                }
            }
        }
        if !closed {
            state.danmaku_stream = Some(rx);
        }
        if !incoming.is_empty() {
            for entry in &mut incoming {
                entry.time = now;
            }
            state.danmaku.append(&mut incoming);
            state.danmaku.retain(|entry| entry.time >= now - 120.0);
            if state.danmaku.len() > 2000 {
                let drop = state.danmaku.len() - 2000;
                state.danmaku.drain(..drop);
            }
            state.danmaku_lanes =
                danmaku_lane_plan(&state.danmaku, f64::from(state.settings.danmaku_seconds()));
            dirty = true;
        }
    }
    dirty
}
/// 页面加载结果与预加载任务。
fn poll_page_load(state: &mut AppState) -> bool {
    let mut dirty = false;
    if let Some(rx) = &state.pending {
        match rx.try_recv() {
            Ok(loaded) => dirty = state.apply_loaded(loaded),
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                state.pending = None;
                dirty = true;
            }
        }
    }
    if let Some(rx) = state.detail_sources_pending.take() {
        match rx.try_recv() {
            Ok(Loaded::DetailSources(sources)) => {
                dirty |= state.apply_loaded_detail_sources(sources);
            }
            Ok(_) => {}
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                state.detail_sources_pending = Some(rx);
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
        }
    }
    if state.poll_preload_job() {
        dirty = true;
    }
    dirty
}
/// 分享页嗅探结果：拿到真实媒体地址就起播；失败退回原地址，交给播放器给用户一句错误。
pub(super) fn poll_sniff(state: &mut AppState) -> bool {
    if state.screen != Screen::Player {
        state.sniff_pending = None;
        state.sniff_resume = None;
        return false;
    }
    let Some(rx) = state.sniff_pending.take() else {
        return false;
    };
    match rx.try_recv() {
        Ok(Loaded::Parsed { url, header }) => {
            state.push_log(pholix_ui::tf!("log.sniff_hit", ("url", &url)));
            let preloadable = state
                .sniff_resume
                .take()
                .is_none_or(|(_, _, preloadable)| preloadable);
            state.start_player_media(&url, &header, preloadable);
            true
        }
        Ok(Loaded::Failed(message)) => {
            state.push_log(pholix_ui::tf!("log.sniff_fail", ("message", &message)));
            if let Some((source, header, preloadable)) = state.sniff_resume.take() {
                state.start_player_media(&source, &header, preloadable);
            }
            true
        }
        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
            if let Some((source, header, preloadable)) = state.sniff_resume.take() {
                state.start_player_media(&source, &header, preloadable);
            }
            true
        }
        Ok(_) => {
            if let Some((source, header, preloadable)) = state.sniff_resume.take() {
                state.start_player_media(&source, &header, preloadable);
            }
            true
        }
        Err(std::sync::mpsc::TryRecvError::Empty) => {
            state.sniff_pending = Some(rx);
            false
        }
    }
}
/// 定时重绘：直播每 60 秒重算节目名，播放页按弹幕密度定帧率。
fn poll_tick(state: &mut AppState, now: f64) -> bool {
    let mut dirty = false;
    // 首页工具栏时钟：按分钟显示并只在分钟变化时刷新，避免每秒重绘整棵视图树。
    if state.screen == Screen::Home && !state.home.clock_frozen() {
        let minute = now_millis() / 60_000;
        if minute != state.home_clock_min {
            state.home_clock_min = minute;
            state
                .home
                .set_clock(pholix_live::epg::format_clock(minute * 60_000));
            dirty = true;
        }
    }
    // 直播页每分钟重算“正在播”，跨零点的节目名也会更新。
    if state.screen == Screen::Live && now - state.epg_tick >= 60.0 {
        state.epg_tick = now;
        if !state.epg.is_empty() {
            state.refresh_epg_labels();
            dirty = true;
        }
    }
    // 播放页的时间/状态标签需要稳定重绘；画面本身由媒体后端推送。
    // 弹幕滚动需要逐帧位置，只有确实有弹幕在屏时才提高到 30fps。
    let danmaku_step =
        if state.screen == Screen::Player && state.danmaku_on && !state.danmaku.is_empty() {
            1.0 / 30.0
        } else {
            0.5
        };
    if state.screen == Screen::Player && now - state.tick >= danmaku_step {
        state.tick = now;
        dirty = true;
    }
    dirty
}
impl AppState {
    /// 当前是否第一次真正开始播放（播放页 + 媒体 Playing）。
    pub(crate) fn note_first_play(&mut self) -> bool {
        let playing = self.screen == Screen::Player
            && self
                .media
                .as_ref()
                .is_some_and(|clip| clip.state() == rune::PlayerState::Playing);
        self.record_first_play(playing)
    }

    /// 记下第一次起播请求的时间（详情点播放 / 直播换台 / 直接起播）。
    pub(crate) fn note_play_request(&mut self) {
        if self.first_play_ms.is_none() && self.play_started_at.is_none() {
            self.play_started_at = Some(std::time::Instant::now());
        }
    }

    /// 首播耗时从「发出起播请求」算到媒体第一次 `Playing`，不是从进程启动算。
    pub(crate) fn record_first_play(&mut self, playing: bool) -> bool {
        if !playing || self.first_play_ms.is_some() {
            return false;
        }
        let ms = self.play_started_at.map_or_else(
            || self.started_at.elapsed().as_millis(),
            |t| t.elapsed().as_millis(),
        );
        self.first_play_ms = Some(ms);
        #[cfg(not(target_arch = "wasm32"))]
        {
            eprintln!("pholix: first_play_ms={ms}");
            if let Some(dir) = catalog::data_dir() {
                // 指标是旁路：写失败不影响播放。
                let _ = append_play_metric(&dir, ms);
            }
        }
        self.push_log(pholix_ui::tf!("log.first_play", ("ms", &ms)));
        true
    }
}

/// 把一次首播耗时追加到数据目录的 `metrics.jsonl`（每行一条 JSON）。
/// 平台与版本取编译期，时间取当前 epoch 毫秒；发布前的北极星数据从这里汇总。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn append_play_metric(
    dir: &std::path::Path,
    first_play_ms: u128,
) -> std::io::Result<()> {
    use std::io::Write;
    let ms = u64::try_from(first_play_ms).unwrap_or(u64::MAX);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis());
    std::fs::create_dir_all(dir)?;
    let line = format!(
        "{{\"ts_ms\":{now},\"platform\":\"{}\",\"version\":\"{}\",\"first_play_ms\":{ms}}}\n",
        std::env::consts::OS,
        env!("CARGO_PKG_VERSION"),
    );
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("metrics.jsonl"))?;
    file.write_all(line.as_bytes())
}

/// 播放页每帧：跳过片头片尾、预加载、历史落盘、播毕续播、失败回退。
fn poll_playback(state: &mut AppState, now: f64, tx: &mut Tx) -> bool {
    let mut dirty = state.note_first_play();
    let Some(snapshot) = playback_snapshot(state) else {
        return dirty;
    };
    // 音频播放没有视频表面的逐帧唤醒：正在播放时每 250ms 让窗口 poll 一次，位置变化再
    // 报告一次脏，进度与控制才会走字；锁屏/后台也要靠这次唤醒推进进度、落盘历史、跳片尾
    // 与自动连播（控制条隐藏时画面无变化，不重绘）。
    if snapshot.playing && !snapshot.ended {
        tx.wake_after(std::time::Duration::from_millis(250));
    }
    // 画面里会变的是整秒时钟（进度条 250ms 走不到一个像素）：整秒变化才重绘。
    let second = snapshot.time.floor();
    if state.player_controls_visible && second.is_finite() && second != state.playback_clock {
        state.playback_clock = second;
        dirty = true;
    }
    let time = match skip_target(state, &snapshot) {
        Some(target) => {
            if let Some(clip) = state.media.as_ref() {
                clip.seek(target);
            }
            dirty = true;
            target
        }
        None => snapshot.time,
    };
    if state.preload_tick(now, snapshot.playing) {
        dirty = true;
    }
    state.save_history(time, snapshot.duration, snapshot.ended, now);
    if snapshot.ended && poll_playback_end(state) {
        dirty = true;
    }
    if poll_playback_failure(state) {
        dirty = true;
    }
    dirty
}
/// 播放页这一刻的播放器状态；不在播放页或没有播放器时为 `None`。
struct PlaybackSnapshot {
    time: f64,
    duration: Option<f64>,
    ended: bool,
    playing: bool,
}
fn playback_snapshot(state: &AppState) -> Option<PlaybackSnapshot> {
    if state.screen != Screen::Player {
        return None;
    }
    let clip = state.media.as_ref()?;
    Some(PlaybackSnapshot {
        time: clip.time(),
        duration: clip.duration(),
        ended: matches!(clip.state(), rune::PlayerState::Ended),
        playing: clip.is_playing(),
    })
}
/// 命中片头/片尾段时给出要跳到的秒数；不跳时为 `None`。
fn skip_target(state: &AppState, snapshot: &PlaybackSnapshot) -> Option<f64> {
    let duration_ms = (snapshot.duration.unwrap_or_default() * 1000.0) as i64;
    let position_ms = (snapshot.time * 1000.0) as i64;
    let segment = pholix_playback::skip::active_for(
        &state.skip_segments,
        position_ms,
        state.skip_opening,
        state.skip_ending,
    )
    .or_else(|| {
        pholix_playback::skip::fixed_ending(state.skip_ending, duration_ms)
            .filter(|segment| segment.contains(position_ms))
    })?;
    let target = segment.end_or(duration_ms).max(0) as f64 / 1000.0;
    (target > snapshot.time).then_some(target)
}
/// 播完一集：直播顺延；点播按播放模式重播、停止或自动下一集。
pub(crate) fn poll_playback_end(state: &mut AppState) -> bool {
    if state.player_from_live {
        return state.play_next_live_program();
    }
    match state.play_mode {
        PlayMode::RepeatOne => {
            if let Some(clip) = state.media.as_ref() {
                let restart = if state.skip_opening > 0 {
                    state.skip_opening as f64 / 1000.0
                } else {
                    0.0
                };
                clip.seek(restart);
                clip.play();
            }
            true
        }
        PlayMode::Stop => false,
        PlayMode::Auto => state.play_next_episode(),
    }
}
/// 播放失败：先记错，能自动换线/换集就清掉错误，否则换源搜索。
/// 直播长时间停在 Loading/Ready 且没有画面：按设置切下一条线路，全部失败给明确错误。
fn poll_live_wait(state: &mut AppState) -> bool {
    const LIVE_WAIT_TIMEOUT_MS: i64 = 6_000;
    if state.screen != Screen::Player || !state.player_from_live {
        return false;
    }
    let Some(clip) = state.media.as_ref() else {
        return false;
    };
    if matches!(
        clip.state(),
        rune::PlayerState::Playing | rune::PlayerState::Failed(_) | rune::PlayerState::Ended
    ) || clip.time() > 0.0
    {
        state.live_wait_started = 0;
        return false;
    }
    let now = now_millis();
    if state.live_wait_started == 0 {
        state.live_wait_started = now;
        return false;
    }
    if now.saturating_sub(state.live_wait_started) < LIVE_WAIT_TIMEOUT_MS {
        return false;
    }
    state.live_wait_started = 0;
    if state.settings.settings().live_change && state.next_live_line() {
        state.error = None;
        return true;
    }
    state.playback_failed = true;
    state.error = Some(pholix_ui::t!("live.stream_unavailable").to_owned());
    true
}

fn poll_playback_failure(state: &mut AppState) -> bool {
    if state.playback_failed {
        return false;
    }
    let Some(rune::PlayerState::Failed(message)) = state.media.as_ref().map(|clip| clip.state())
    else {
        return false;
    };
    state.playback_failed = true;
    // 引擎错误是英文且带实现细节（AVFoundation/解码器），只进日志；界面给一句人话。
    state.push_log(format!("playback failed: {message}"));
    state.error = Some(pholix_ui::t!("player.err_unplayable").to_owned());
    if state.player_from_live {
        if state.settings.settings().live_change && state.next_live_line() {
            state.error = None;
        }
        return true;
    }
    let next_line = state
        .detail
        .as_mut()
        .is_some_and(|detail| detail.move_flag(true))
        && state.play_selected();
    if next_line {
        state.error = None;
        return true;
    }
    state.try_source_fallback();
    true
}
