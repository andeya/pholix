//! 播放核心：起播、预加载、进度上报、播放偏好与选集步进。

use super::*;

/// 起播/预取建播放器：点播优先经本地媒体中继（记录缓冲进度），中继不可用回落原始地址。
fn open_clip(
    source: &str,
    header: &std::collections::BTreeMap<String, String>,
    relay_playback: bool,
) -> (Player, Option<MediaPlayback>) {
    if relay_playback && let Some(playback) = media::open(source, header) {
        let clip = new_clip_with_picture(
            playback.local_url(),
            &std::collections::BTreeMap::new(),
            video_picture_available(),
        );
        return (clip, Some(playback));
    }
    (new_clip(source, header), None)
}

/// 播完一集后的行为：自动下一集（默认）、单集循环、播完停止。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum PlayMode {
    #[default]
    Auto,
    RepeatOne,
    Stop,
}

impl PlayMode {
    /// 从 Tap 下标还原（0 自动连播 / 1 单集循环 / 2 播完停止）。
    pub(crate) fn from_index(index: u8) -> Option<Self> {
        match index {
            0 => Some(Self::Auto),
            1 => Some(Self::RepeatOne),
            2 => Some(Self::Stop),
            _ => None,
        }
    }

    /// 三语展示名。
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Auto => pholix_ui::t!("player.mode_auto"),
            Self::RepeatOne => pholix_ui::t!("player.mode_repeat"),
            Self::Stop => pholix_ui::t!("player.mode_stop"),
        }
    }
}

/// 片头或片尾：标记、手写时长、恢复自动与提示共用同一套流程。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SkipSide {
    Opening,
    Ending,
}

impl SkipSide {
    /// 当前写入历史的值（毫秒）：`>0` 手动、`0` 关闭、负值自动。
    pub(crate) fn value(self, state: &AppState) -> i64 {
        match self {
            Self::Opening => state.skip_opening,
            Self::Ending => state.skip_ending,
        }
    }

    /// 手填输入框。
    pub(crate) fn input(self, state: &AppState) -> &TextEdit {
        match self {
            Self::Opening => &state.skip_opening_input,
            Self::Ending => &state.skip_ending_input,
        }
    }

    /// 手填输入框的可变引用。
    pub(crate) fn input_mut(self, state: &mut AppState) -> &mut TextEdit {
        match self {
            Self::Opening => &mut state.skip_opening_input,
            Self::Ending => &mut state.skip_ending_input,
        }
    }

    /// 写入手动值并同步手填输入框文本。
    fn write(self, state: &mut AppState, value: i64) {
        let input = TextEdit::new(skip_input_text(value));
        match self {
            Self::Opening => {
                state.skip_opening = value;
                state.skip_opening_input = input;
            }
            Self::Ending => {
                state.skip_ending = value;
                state.skip_ending_input = input;
            }
        }
    }

    /// 按当前值重填手填输入框。
    fn sync_input(self, state: &mut AppState) {
        let input = TextEdit::new(skip_input_text(self.value(state)));
        match self {
            Self::Opening => state.skip_opening_input = input,
            Self::Ending => state.skip_ending_input = input,
        }
    }

    /// 片头/片尾位置不合法时的提示。
    fn position_error(self) -> String {
        match self {
            Self::Opening => pholix_ui::t!("player.err_opening_position").to_owned(),
            Self::Ending => pholix_ui::t!("player.err_ending_position").to_owned(),
        }
    }

    /// 手填时长超出上限时的提示。
    fn duration_error(self) -> String {
        match self {
            Self::Opening => pholix_ui::t!("player.err_opening_duration").to_owned(),
            Self::Ending => pholix_ui::t!("player.err_ending_duration").to_owned(),
        }
    }

    /// 标记成功提示。
    fn set_done(self, time: &str) -> String {
        match self {
            Self::Opening => pholix_ui::tf!("player.opening_set", ("time", &time)),
            Self::Ending => pholix_ui::tf!("player.ending_set", ("time", &time)),
        }
    }

    /// 恢复自动跳过提示。
    fn reset_done(self) -> String {
        match self {
            Self::Opening => pholix_ui::t!("player.opening_reset_done").to_owned(),
            Self::Ending => pholix_ui::t!("player.ending_reset_done").to_owned(),
        }
    }

    /// 写入时长成功提示。
    fn duration_set(self, time: &str) -> String {
        match self {
            Self::Opening => pholix_ui::tf!("player.opening_duration_set", ("time", &time)),
            Self::Ending => pholix_ui::tf!("player.ending_duration_set", ("time", &time)),
        }
    }

    /// 关闭跳过提示。
    fn off_done(self) -> String {
        match self {
            Self::Opening => pholix_ui::t!("player.opening_off_done").to_owned(),
            Self::Ending => pholix_ui::t!("player.ending_off_done").to_owned(),
        }
    }
}

/// 手填时长的初始文本：手动值给 `mm:ss`，关闭给 `00:00`，自动留空。
fn skip_input_text(value_ms: i64) -> String {
    if value_ms > 0 {
        clock(value_ms as f64 / 1000.0)
    } else if value_ms == 0 {
        "00:00".to_owned()
    } else {
        String::new()
    }
}

/// 解析手填时长：空串为自动（`Ok(None)`），`mm:ss`/`h:mm:ss`/纯秒数为秒数，其余报错。
pub(crate) fn parse_skip_input(text: &str) -> Result<Option<u16>, ()> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let replaced = trimmed.replace('：', ":");
    let normalized = replaced.trim_end_matches(['秒', 's', 'S']).trim();
    let parts = normalized.split(':').collect::<Vec<_>>();
    let seconds = match parts.as_slice() {
        [single] => single.parse::<u32>().map_err(|_| ())?,
        [minutes, secs] => {
            let m = minutes.parse::<u32>().map_err(|_| ())?;
            let s = secs.parse::<u32>().map_err(|_| ())?;
            if s >= 60 {
                return Err(());
            }
            m.checked_mul(60).and_then(|v| v.checked_add(s)).ok_or(())?
        }
        [hours, minutes, secs] => {
            let h = hours.parse::<u32>().map_err(|_| ())?;
            let m = minutes.parse::<u32>().map_err(|_| ())?;
            let s = secs.parse::<u32>().map_err(|_| ())?;
            if m >= 60 || s >= 60 {
                return Err(());
            }
            h.checked_mul(3600)
                .and_then(|v| v.checked_add(m * 60))
                .and_then(|v| v.checked_add(s))
                .ok_or(())?
        }
        _ => return Err(()),
    };
    u16::try_from(seconds).map(Some).map_err(|_| ())
}

impl AppState {
    /// 播放页错误层「重试」：优先重放失败前的请求，其次重新起播当前剧集/频道。
    pub(crate) fn player_retry(&mut self) -> bool {
        self.playback_failed = false;
        self.fallback_stage = None;
        if self.retry_action.is_some() {
            return self.retry_failed();
        }
        self.error = None;
        if self.player_from_live {
            return self.play_channel();
        }
        if self.detail.is_some() {
            return self.play_selected();
        }
        false
    }

    /// 播放页错误层「换源」：清掉失败记录，重新搜索同名影片的其他片源。
    pub(crate) fn retry_source_fallback(&mut self) -> bool {
        if self.player_from_live || self.screen != Screen::Player {
            return false;
        }
        self.fallback_failed.clear();
        self.fallback_exhausted = false;
        self.fallback_stage = None;
        self.error = None;
        if !self.try_source_fallback() {
            self.error = Some(pholix_ui::t!("player.no_fallback_source").to_owned());
        }
        true
    }

    pub(crate) fn play_selected(&mut self) -> bool {
        self.note_play_request();
        // 用户手动选集/换线路时，丢弃在途的自动换源结果。
        self.fallback_stage = None;
        let Some(episode) = self
            .detail
            .as_ref()
            .and_then(DetailState::selected_episode)
            .cloned()
        else {
            return false;
        };
        if episode.url.is_empty() {
            return false;
        }
        let flag = self
            .detail
            .as_ref()
            .and_then(DetailState::selected_flag)
            .map_or_else(String::new, |flag| flag.flag.clone());
        // 多来源线路：起播用选中线路自己的来源站点（请求头、playerContent 与历史都跟着走）。
        if let Some(site) = self
            .detail
            .as_ref()
            .and_then(DetailState::selected_flag_source)
            .map(|source| source.site.clone())
        {
            self.current_site = Some(site);
        }
        let preloaded = self.take_preloaded(&episode.url, &flag);
        self.clear_preload();
        if let Some(old) = self.media.take() {
            old.pause();
        }
        self.media_playback = None;
        self.error = None;
        self.apply_playback_metadata(None);
        self.player_from_live = false;
        // 自动换源会在这里交接待续位置；手动选集通常为 0。
        self.result_position_ms = std::mem::take(&mut self.fallback_resume_ms);
        self.enter_player();
        self.episode_url.clone_from(&episode.url);
        self.history_key = self.detail.as_ref().map_or_else(String::new, |detail| {
            pholix_core::browse::work_key(detail.vod())
        });
        if let Some(preloaded) = preloaded {
            return self.start_preloaded(preloaded);
        }
        if let Some(site) = self.current_site.clone()
            && needs_player_content(&site)
        {
            let retry = RetryAction::Player {
                site: site.clone(),
                flag: flag.clone(),
                id: episode.url.clone(),
            };
            if self.set_request(
                catalog::player(site, flag, episode.url.clone(), None),
                retry,
            ) {
                return true;
            }
        }
        let header = self
            .current_site
            .as_ref()
            .map_or_else(std::collections::BTreeMap::new, |site| site.header.clone());
        self.start_player(&episode.url, &header, true);
        true
    }
    /// 每帧采样播放器并发送状态变化/10 秒心跳；401/403 后不再上报。
    pub(crate) fn poll_playback_report(&mut self, now: f64) {
        while let Ok(reply) = self.report_rx.try_recv() {
            if matches!(reply, Ok(401 | 403))
                && let Some(reporter) = self.playback_report.as_mut()
            {
                reporter.deny();
            }
        }
        if self.screen != Screen::Player || self.media.is_none() {
            self.finish_playback_report();
            return;
        }
        if self.playback_report.is_none() {
            let (Some(item), Some(site)) = (self.report_item.clone(), self.report_site.clone())
            else {
                return;
            };
            if !pholix_spider::plain::is_spider(&site) {
                self.report_item = None;
                return;
            }
            self.playback_report = Some(report::Reporter::new(item, now));
        }
        let Some(sample) = self.report_sample() else {
            return;
        };
        let actions = match self.playback_report.as_mut() {
            Some(reporter) => reporter.update(now, &sample),
            None => return,
        };
        for action in actions {
            let Some(payload) = self
                .playback_report
                .as_ref()
                .map(|reporter| reporter.payload(&action))
            else {
                return;
            };
            self.send_playback_report(payload);
        }
    }
    /// 结束当前回报会话并发送 `stop`。
    pub(crate) fn finish_playback_report(&mut self) {
        let Some(mut reporter) = self.playback_report.take() else {
            return;
        };
        if let Some(sample) = self.report_sample()
            && let Some(action) = reporter.finish(&sample)
        {
            self.send_playback_report(reporter.payload(&action));
        }
        self.report_item = None;
        self.report_site = None;
    }
    pub(crate) fn report_sample(&self) -> Option<report::Sample> {
        let clip = self.media.as_ref()?;
        let state = clip.state();
        Some(report::Sample {
            position: clip.time(),
            duration: clip.duration(),
            playing: clip.is_playing(),
            buffering: matches!(state, rune::PlayerState::Loading),
            ended: matches!(state, rune::PlayerState::Ended),
        })
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn send_playback_report(&self, payload: String) {
        let Some(site) = self.report_site.clone() else {
            return;
        };
        catalog::report(site, payload, self.report_tx.clone(), self.wake.0.clone());
    }
    /// 创建播放器；`headers` 只在非空时挂到每个媒体请求。
    pub(crate) fn start_player(
        &mut self,
        source: &str,
        header: &std::collections::BTreeMap<String, String>,
        preloadable: bool,
    ) {
        let (source, external) = resolve_play_source(source);
        if let Some(url) = external {
            self.pending_external_play = Some(url);
            return;
        }
        let Some(source) = source else {
            return;
        };
        let source = source.as_str();
        // 分享页/播放页（非媒体扩展名）：先嗅探页面里的真实媒体地址，再起播。
        if !self.player_from_live
            && !looks_like_media_url(source)
            && self.start_sniff_play(source, header, preloadable)
        {
            return;
        }
        self.start_player_media(source, header, preloadable);
    }
    /// 已完成嗅探/解析的媒体地址直接建播放器。
    pub(crate) fn start_player_media(
        &mut self,
        source: &str,
        header: &std::collections::BTreeMap<String, String>,
        preloadable: bool,
    ) {
        let (clip, playback) = open_clip(source, header, !self.player_from_live);
        self.start_player_clip(source, clip, header, playback);
        self.begin_preload_watch(preloadable);
    }
    /// 发起页面嗅探；后台结果由 `poll_sniff` 收回。返回是否已挂上等待。
    pub(crate) fn start_sniff_play(
        &mut self,
        source: &str,
        header: &std::collections::BTreeMap<String, String>,
        preloadable: bool,
    ) -> bool {
        let Some(rx) = catalog::sniff_media(source.to_owned(), header.clone(), self.wake.0.clone())
        else {
            return false;
        };
        self.sniff_pending = Some(rx);
        self.sniff_resume = Some((source.to_owned(), header.clone(), preloadable));
        self.preloader.clear();
        true
    }
    /// 接管已有播放器（预取命中或新建）；起播位置与偏好在这里统一应用。
    pub(crate) fn start_player_clip(
        &mut self,
        source: &str,
        clip: Player,
        header: &std::collections::BTreeMap<String, String>,
        playback: Option<MediaPlayback>,
    ) {
        self.note_play_request();
        self.playback_failed = false;
        self.live_wait_started = if self.player_from_live {
            now_millis()
        } else {
            0
        };
        self.subtitle_note.clear();
        self.subtitle_more = None;
        self.subtitle_delay = 0.0;
        self.media_headers.clone_from(header);
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.media_key = new_media_key();
        }
        if let Some(old) = self.media.take() {
            old.pause();
        }
        self.media_playback = None;
        clip.set_muted(false);
        // 系统媒体音量平台把播放器增益固定在 1.0，音量手势直接改系统媒体音量。
        let gain = if pholix_platform::system::volume_supported() {
            1.0
        } else {
            f32::from(self.settings.volume()) / 100.0
        };
        clip.set_volume(gain);
        self.refresh_system_volume();
        clip.set_looping(self.play_mode == PlayMode::RepeatOne);
        clip.play();
        self.skip_opening = pholix_playback::skip::TIME_UNSET;
        self.skip_ending = pholix_playback::skip::TIME_UNSET;
        self.history_scale = None;
        self.player_subtitle_style = false;
        self.player_danmaku_style = false;
        self.player_grade_sheet = false;
        self.player_skip_sheet = false;
        self.player_skip_error = None;
        if self.detail.is_none() {
            self.rev_sort = false;
            self.rev_play = false;
        }
        let mut start = self.result_position_ms.max(0);
        let mut rate = if self.player_from_live {
            self.play_rate
        } else {
            self.settings.settings().speed
        };
        if !self.player_from_live
            && let Some(record) = self.history_db.load(&self.history_key)
        {
            if let Some(saved) = history_rate(record.speed) {
                rate = saved;
            }
            self.history_scale = history_scale(record.scale);
            self.rev_play = record.rev_play;
            self.skip_opening = record.opening;
            self.skip_ending = record.ending;
            let resume =
                pholix_playback::history::resume_ms(&record, &self.episode_url).unwrap_or(0);
            start = pholix_playback::skip::start_position_with_result(
                &self.skip_segments,
                record.opening,
                resume,
                start,
            );
        }
        self.play_rate = rate;
        clip.set_rate(rate);
        if start > 0 {
            clip.seek(start as f64 / 1000.0);
        }
        self.result_position_ms = 0;
        if !self.player_from_live {
            self.load_danmaku(source);
            self.start_danmaku_search();
        }
        self.player_speed_hold = None;
        self.player_favorite = !self.player_from_live
            && !self.history_key.is_empty()
            && self.history_db.is_favorite(&self.history_key);
        self.media = Some(clip);
        self.media_playback = playback;
        self.error = None;
        self.prepare_silence_scan();
    }
    /// 清空预取：递增代次让在途结果失效，并释放已解码的播放器。
    pub(crate) fn clear_preload(&mut self) {
        self.preload_epoch = self.preload_epoch.wrapping_add(1);
        self.preloader.clear();
        self.preload_target = None;
        self.preload_job = None;
    }
    /// 下一集（线路名 + 地址）；直播、解析路径、末集与已选中地址不预取。
    pub(crate) fn next_preload_episode(&self) -> Option<(String, String)> {
        let detail = self.detail.as_ref()?;
        if self.player_from_live {
            return None;
        }
        let flag = detail.selected_flag()?.flag.clone();
        let current = detail.selected_episode()?;
        let next = detail.adjacent_episode(!self.rev_play)?;
        if next.url.is_empty()
            || next.url == current.url
            || next.selected
            || pholix_playback::SourceUrl::is_resolved(&next.url)
        {
            return None;
        }
        Some((next.url.clone(), flag))
    }
    /// 起播后开始 15 秒计时；`preloadable=false` 表示解析路径不能预取。
    pub(crate) fn begin_preload_watch(&mut self, preloadable: bool) {
        self.clear_preload();
        // Android 的硬件解码器实例有限：当前集占着 MediaCodec 时再预建下一集会抢不到解码器，
        // 失败后连当前集也一起崩；移动端暂不预取，切集时重新起播。
        if cfg!(target_os = "android")
            || !preloadable
            || self.player_from_live
            || !self.settings.settings().preload_next
            || self.next_preload_episode().is_none()
        {
            return;
        }
        self.preloader.update(false);
    }
    /// 播放进度推进；累计满 15 秒时触发一次预取。
    pub(crate) fn preload_tick(&mut self, now: f64, playing: bool) -> bool {
        if !self.preloader.is_waiting() {
            return false;
        }
        if !self.settings.settings().preload_next {
            self.clear_preload();
            return false;
        }
        let now_ms = (now * 1000.0) as i64;
        if !self.preloader.on_time_changed(playing, now_ms) {
            return false;
        }
        self.start_preload_next();
        true
    }
    /// 解析并预解码下一集：type 4 先请求 `playerContent`，其余直接建播放器。
    pub(crate) fn start_preload_next(&mut self) {
        let Some((episode_url, flag)) = self.next_preload_episode() else {
            self.preloader.clear();
            return;
        };
        let Some(site) = self.current_site.clone() else {
            self.preloader.clear();
            return;
        };
        if needs_player_content(&site) {
            #[cfg(not(target_arch = "wasm32"))]
            {
                let Some(rx) =
                    catalog::player(site, flag.clone(), episode_url.clone(), self.wake.0.clone())
                else {
                    self.preloader.clear();
                    return;
                };
                self.preload_job = Some(PreloadJob {
                    epoch: self.preload_epoch,
                    episode_url,
                    flag,
                    rx,
                });
            }
            #[cfg(target_arch = "wasm32")]
            {
                let _ = (flag, episode_url);
                self.preloader.clear();
            }
            return;
        }
        // 分享页没法直接预取（要先嗅探出真实地址），等真正起播再预取下一集。
        if !looks_like_media_url(&episode_url) {
            self.preloader.clear();
            return;
        }
        let (clip, playback) = open_clip(&episode_url, &site.header, true);
        clip.preload();
        self.preload_target = Some(PreloadedVod {
            source: episode_url.clone(),
            episode_url,
            flag,
            header: site.header,
            result: None,
            clip,
            playback,
        });
    }
    /// 收取 type 4 预取请求；代次不符或连接断开时丢弃。
    pub(crate) fn poll_preload_job(&mut self) -> bool {
        let Some(job) = self.preload_job.take() else {
            return false;
        };
        match job.rx.try_recv() {
            Ok(Loaded::Play(play)) => {
                self.accept_preload(*play, job.epoch, &job.episode_url, &job.flag);
                true
            }
            Ok(_) => {
                if job.epoch == self.preload_epoch {
                    self.clear_preload();
                }
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.preload_job = Some(job);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                if job.epoch == self.preload_epoch {
                    self.clear_preload();
                }
                true
            }
        }
    }
    /// type 4 的预取结果：拒绝需要二次解析/空地址的载荷。
    pub(crate) fn accept_preload(
        &mut self,
        play: VodResult,
        epoch: u64,
        episode_url: &str,
        flag: &str,
    ) {
        if epoch != self.preload_epoch
            || self.screen != Screen::Player
            || !self.settings.settings().preload_next
        {
            return;
        }
        let Some((expected_url, expected_flag)) = self.next_preload_episode() else {
            self.clear_preload();
            return;
        };
        if expected_url != episode_url
            || expected_flag != flag
            || play.parse == Some(1)
            || !play.msg.is_empty()
        {
            self.clear_preload();
            return;
        }
        let Some(url) = play.url.as_ref() else {
            self.clear_preload();
            return;
        };
        let index = usize::try_from(url.position).unwrap_or_default();
        let source = url
            .values
            .get(index)
            .or_else(|| url.values.first())
            .map(|value| value.v.clone())
            .unwrap_or_default();
        if source.is_empty() || !looks_like_media_url(&source) {
            self.clear_preload();
            return;
        }
        let (clip, playback) = open_clip(&source, &play.header, true);
        clip.preload();
        self.preload_target = Some(PreloadedVod {
            episode_url: episode_url.to_owned(),
            flag: flag.to_owned(),
            source,
            header: play.header.clone(),
            result: Some(Box::new(play)),
            clip,
            playback,
        });
    }
    /// 取走与目标剧集/线路匹配且未失败的预取。
    pub(crate) fn take_preloaded(&mut self, episode_url: &str, flag: &str) -> Option<PreloadedVod> {
        let target = self.preload_target.take()?;
        accepts_preload(&target, episode_url, flag).then_some(target)
    }
    /// 接管预取播放器；type 4 载荷里的字幕/弹幕/跳过一并应用。
    pub(crate) fn start_preloaded(&mut self, preloaded: PreloadedVod) -> bool {
        if let Some(play) = preloaded.result.as_deref() {
            self.apply_play_metadata(play);
        }
        self.start_player_clip(
            &preloaded.source,
            preloaded.clip,
            &preloaded.header,
            preloaded.playback,
        );
        self.begin_preload_watch(true);
        true
    }
    /// Refresh film/episode names from the current detail and optional payload.
    pub(crate) fn apply_playback_metadata(&mut self, result: Option<&VodResult>) {
        let Some((title, artist, episode_label, artwork)) =
            self.detail.as_ref().and_then(|detail| {
                let episode = detail.selected_episode()?;
                let metadata = pholix_playback::metadata::MediaMetadata::from_vod(
                    detail.vod(),
                    detail.selected_flag(),
                    episode,
                    result,
                );
                Some((
                    if metadata.title.is_empty() {
                        episode.name.clone()
                    } else {
                        metadata.title
                    },
                    metadata.artist,
                    metadata.episode_label,
                    metadata.artwork,
                ))
            })
        else {
            return;
        };
        self.player_title = title;
        self.player_artist = artist;
        self.player_episode_label = episode_label;
        self.player_artwork = artwork;
    }
    /// 播放载荷里与当前会话有关的字段。
    pub(crate) fn apply_play_metadata(&mut self, play: &VodResult) {
        self.push_log(pholix_ui::tf!("log.play", ("title", &self.player_title)));
        self.finish_playback_report();
        self.report_item = play.playback_report.clone();
        self.report_site = self.current_site.clone();
        self.load_subtitles(&play.subs);
        // 上次调整过的画质要在每次起播时重新挂上：画质链属于播放器实例，不随设置自动恢复。
        if let Some(clip) = &self.media {
            apply_grade(clip, &self.settings);
        }
        self.skip_segments = play
            .skip_segments
            .iter()
            .filter_map(pholix_playback::skip::Segment::from_model)
            .collect();
        self.set_danmaku_sources(play.danmaku.clone());
        self.rebuild_danmaku_tracks();
        self.result_position_ms = play.position.unwrap_or(0).max(0);
        self.apply_playback_metadata(Some(play));
    }
    /// 每两秒落一次历史；片尾把进度归零，下次从头播放。
    pub(crate) fn save_history(&mut self, time: f64, duration: Option<f64>, ended: bool, now: f64) {
        self.save_history_inner(time, duration, ended, now, false);
    }

    /// 离开播放页前立即落盘当前进度，不受 2 秒节流限制。
    pub(crate) fn flush_history(&mut self, time: f64, duration: Option<f64>, ended: bool) {
        self.save_history_inner(time, duration, ended, 0.0, true);
    }

    fn save_history_inner(
        &mut self,
        time: f64,
        duration: Option<f64>,
        ended: bool,
        now: f64,
        force: bool,
    ) {
        if self.player_from_live
            || self.history_key.is_empty()
            || self.settings.settings().incognito
            || (!force && now - self.history_at < 2.0)
        {
            return;
        }
        self.history_at = now;
        let Some(detail) = self.detail.as_ref() else {
            return;
        };
        let vod = detail.vod();
        let position = if ended { 0 } else { (time * 1000.0) as i64 };
        let duration = duration.map_or(0, |value| (value * 1000.0) as i64);
        let mut record = self.history_db.load(&self.history_key).unwrap_or_default();
        if record.key.is_empty() {
            record.opening = pholix_playback::skip::TIME_UNSET;
            record.ending = pholix_playback::skip::TIME_UNSET;
        }
        record.key.clone_from(&self.history_key);
        record.vod_pic = Some(vod.vod_pic.clone());
        record.vod_name = Some(vod.vod_name.clone());
        record.site_key = self.current_site.as_ref().map(|site| site.key.clone());
        record.vod_id = Some(vod.vod_id.clone());
        record.episode_name = detail
            .selected_episode()
            .map(|episode| episode.name.clone());
        record.vod_flag = detail.selected_flag().map(|flag| flag.flag.clone());
        record.vod_remarks = Some(vod.vod_remarks.clone());
        record.vod_year = Some(vod.vod_year.clone());
        record.type_name = Some(vod.type_name.clone());
        record.episode_url = Some(self.episode_url.clone());
        record.create_time = now_millis();
        record.position = position;
        record.duration = duration;
        self.merge_history(&mut record);
        self.history_db.save(&record);
    }
    /// 离开播放页回详情前：把当前进度落盘，并把详情页续播点更新为刚看的剧集与进度。
    ///
    /// 详情页的「继续播放」因此始终记住当前剧集；看到片尾则清掉续播提示，下次从头播。
    pub(crate) fn finish_player_for_detail(&mut self) {
        if self.player_from_live || self.detail.is_none() {
            return;
        }
        let Some(clip) = self.media.as_ref() else {
            return;
        };
        let ended = matches!(clip.state(), rune::PlayerState::Ended);
        let time = clip.time();
        let duration = clip.duration();
        let position = if ended {
            0
        } else {
            (time.max(0.0) * 1000.0) as i64
        };
        let incognito = self.settings.settings().incognito;
        if !incognito {
            self.flush_history(time, duration, ended);
        }
        if let Some(detail) = self.detail.as_mut() {
            if incognito {
                detail.clear_resume();
            } else {
                detail.remember_resume(position);
            }
        }
    }

    /// 保存前合并同名历史：同名且时长差不超过 10 分钟的
    /// 旧记录把片头/片尾让给新记录后删除。
    pub(crate) fn merge_history(&mut self, record: &mut pholix_store::model::HistoryRecord) {
        let Some(name) = record.vod_name.as_deref() else {
            return;
        };
        let items = self.history_db.named(name);
        let merged = pholix_playback::history::merge_same_name(record, &items);
        if let Some(opening) = merged.opening {
            record.opening = opening;
        }
        if let Some(ending) = merged.ending {
            record.ending = ending;
        }
        for key in &merged.delete_keys {
            self.history_db.delete_history(key);
        }
    }
    /// 当前播放是否可写历史：只在点播播放页且有历史键时。
    pub(crate) fn can_record_history(&self) -> bool {
        self.screen == Screen::Player && !self.player_from_live && !self.history_key.is_empty()
    }
    /// 读改写当前历史记录；无痕模式只改内存，新记录补齐剧集信息。
    pub(crate) fn persist_history(
        &mut self,
        update: impl FnOnce(&mut pholix_store::model::HistoryRecord),
    ) {
        if !self.can_record_history() || self.settings.settings().incognito {
            return;
        }
        let mut record = self.history_db.load(&self.history_key).unwrap_or_default();
        if record.key.is_empty() {
            record.opening = pholix_playback::skip::TIME_UNSET;
            record.ending = pholix_playback::skip::TIME_UNSET;
            if let Some(detail) = self.detail.as_ref() {
                let vod = detail.vod();
                record.vod_pic = Some(vod.vod_pic.clone());
                record.vod_name = Some(vod.vod_name.clone());
                record.site_key = self.current_site.as_ref().map(|site| site.key.clone());
                record.vod_id = Some(vod.vod_id.clone());
                record.episode_name = detail
                    .selected_episode()
                    .map(|episode| episode.name.clone());
                record.vod_flag = detail.selected_flag().map(|flag| flag.flag.clone());
                record.vod_remarks = Some(vod.vod_remarks.clone());
                record.vod_year = Some(vod.vod_year.clone());
                record.type_name = Some(vod.type_name.clone());
                record.episode_url = Some(self.episode_url.clone());
            }
        }
        record.key.clone_from(&self.history_key);
        update(&mut record);
        self.history_db.save(&record);
    }
    /// 把当前片头/片尾写回历史。
    pub(crate) fn persist_skip_values(&mut self) {
        let (opening, ending) = (self.skip_opening, self.skip_ending);
        self.persist_history(|record| {
            record.opening = opening;
            record.ending = ending;
        });
    }
    /// 当前画面比例：历史手写值优先，否则用设置页默认。
    pub(crate) fn scale_mode(&self) -> u8 {
        self.history_scale
            .unwrap_or_else(|| self.settings.scale_mode())
    }
    /// 切换画面比例：点播有历史时写回该条历史，否则改全局默认。
    pub(crate) fn cycle_scale(&mut self) -> bool {
        let next = (self.scale_mode() + 1) % 3;
        self.set_scale(next);
        true
    }
    /// 写入画面比例。
    pub(crate) fn set_scale(&mut self, mode: u8) -> bool {
        let mode = mode.min(2);
        if self.can_record_history() {
            self.history_scale = Some(mode);
            self.persist_history(|record| record.scale = i32::from(mode));
        } else {
            self.history_scale = None;
            self.settings.set_scale_mode(mode);
            save_settings(self.settings.settings());
        }
        true
    }
    /// 把当前倍速写回历史。
    pub(crate) fn record_speed(&mut self, rate: f32) {
        if self.can_record_history() {
            self.persist_history(|record| record.speed = rate);
        }
    }
    /// 把当前进度设为片头。
    pub(crate) fn mark_opening(&mut self) -> bool {
        self.mark_skip(SkipSide::Opening)
    }
    /// 把当前进度到片尾的时长设为片尾。
    pub(crate) fn mark_ending(&mut self) -> bool {
        self.mark_skip(SkipSide::Ending)
    }
    /// 把当前播放进度写入片头或片尾。
    fn mark_skip(&mut self, side: SkipSide) -> bool {
        let Some((position, duration)) = self.media.as_ref().map(|clip| {
            (
                (clip.time() * 1000.0) as i64,
                (clip.duration().unwrap_or_default() * 1000.0) as i64,
            )
        }) else {
            return false;
        };
        self.set_skip_position(side, position, duration)
    }
    /// 校验并写入手动位置：片头存起始毫秒，片尾存距片尾的毫秒数；超限时提示并拒绝。
    pub(crate) fn set_skip_position(
        &mut self,
        side: SkipSide,
        position_ms: i64,
        duration_ms: i64,
    ) -> bool {
        if !self.can_record_history() {
            return false;
        }
        let valid = match side {
            SkipSide::Opening => pholix_playback::skip::can_set_opening(position_ms, duration_ms),
            SkipSide::Ending => pholix_playback::skip::can_set_ending(position_ms, duration_ms),
        };
        if !valid {
            let note = side.position_error();
            self.subtitle_note = note.clone();
            self.player_notice(note);
            return false;
        }
        let value = match side {
            SkipSide::Opening => position_ms,
            SkipSide::Ending => duration_ms - position_ms,
        };
        side.write(self, value);
        self.player_skip_error = None;
        self.persist_skip_values();
        let note = side.set_done(&clock(value as f64 / 1000.0));
        self.skip_notice(note);
        true
    }
    /// 片头/片尾恢复自动跳过。
    pub(crate) fn reset_skip(&mut self, side: SkipSide) -> bool {
        if !self.can_record_history() {
            return false;
        }
        side.write(self, pholix_playback::skip::AUTO_SKIP);
        self.player_skip_error = None;
        self.persist_skip_values();
        let note = side.reset_done();
        self.skip_notice(note);
        true
    }
    /// 片头片尾时长浮层开关。
    pub(crate) fn toggle_player_skip_sheet(&mut self) -> bool {
        if self.screen != Screen::Player {
            return false;
        }
        let open = !self.player_skip_sheet;
        self.player_skip_sheet = open;
        if open {
            self.player_info = false;
            self.player_subtitle_style = false;
            self.player_danmaku_style = false;
            self.player_grade_sheet = false;
            SkipSide::Opening.sync_input(self);
            SkipSide::Ending.sync_input(self);
            self.player_skip_error = None;
        }
        self.note_player_interaction();
        true
    }
    /// 应用手填时长：留空恢复自动、`mm:ss`/秒数写入时长、`0` 关闭。
    pub(crate) fn apply_skip_input(&mut self, side: SkipSide) -> bool {
        if self.screen != Screen::Player {
            return false;
        }
        match parse_skip_input(&side.input(self).text) {
            Ok(None) => {
                if !self.reset_skip(side) {
                    return false;
                }
            }
            Ok(Some(seconds)) => {
                if !self.set_skip_duration(side, seconds) {
                    return false;
                }
            }
            Err(()) => {
                let note = pholix_ui::t!("player.err_skip_format").to_owned();
                self.skip_error(note);
                return false;
            }
        }
        side.sync_input(self);
        self.player_skip_error = None;
        true
    }
    /// 当前媒体的总时长（毫秒）；未知时为 0。
    fn media_duration_ms(&self) -> i64 {
        self.media
            .as_ref()
            .and_then(|clip| clip.duration())
            .map_or(0, |seconds| (seconds * 1000.0) as i64)
    }
    /// 多条音频轨时给出「序号/总数 · 轨名」，供播放页按钮显示。
    pub(crate) fn audio_track_label(&self) -> Option<String> {
        let clip = self.media.as_ref()?;
        audio_track_label_for(&clip.audio_tracks(), clip.active_audio_track())
    }
    /// 切到下一条音频轨（由 Rune 保持当前播放位置）；不足两条或选择被拒时返回 `false`。
    pub(crate) fn cycle_audio_track(&mut self) -> bool {
        let Some(clip) = self.media.as_ref() else {
            return false;
        };
        let Some(id) = next_audio_track_id(&clip.audio_tracks(), clip.active_audio_track()) else {
            return false;
        };
        clip.select_audio_track(id)
    }
    /// 写入片头/片尾时长（秒）：`0` 关闭跳过，`>0` 覆盖为跳过前/末尾 N 秒。
    pub(crate) fn set_skip_duration(&mut self, side: SkipSide, seconds: u16) -> bool {
        if !self.can_record_history() {
            return false;
        }
        let duration = self.media_duration_ms();
        let value = i64::from(seconds) * 1000;
        let limit = pholix_playback::skip::op_ed_limit(duration);
        if seconds > 0 && (value > limit || (duration > 0 && value >= duration)) {
            let note = side.duration_error();
            self.skip_error(note);
            return false;
        }
        side.write(self, value);
        self.player_skip_error = None;
        self.persist_skip_values();
        let note = if seconds == 0 {
            side.off_done()
        } else {
            side.duration_set(&clock(f64::from(seconds)))
        };
        self.skip_notice(note);
        true
    }
    /// 片头/片尾提示：写日志、字幕提示与 HUD 轻提示。
    fn skip_notice(&mut self, note: String) {
        self.push_log(note.clone());
        self.subtitle_note = note.clone();
        self.player_notice(note);
    }
    /// 片头/片尾错误提示：字幕、浮层内错误行与 HUD 轻提示。
    fn skip_error(&mut self, note: String) {
        self.subtitle_note = note.clone();
        self.player_skip_error = Some(note.clone());
        self.player_notice(note);
    }
    /// 播放页切上/下一集并留在播放页；没有对应剧集时不动。
    pub(crate) fn step_episode(&mut self, next: bool) -> bool {
        if self.player_from_live {
            let forward = if self.settings.settings().live_invert {
                !next
            } else {
                next
            };
            let moved = self.switch_live_channel(forward);
            if !moved {
                self.player_notice(if forward {
                    pholix_ui::t!("player.no_next_channel")
                } else {
                    pholix_ui::t!("player.no_prev_channel")
                });
            }
            return moved;
        }
        let forward = if self.rev_play { !next } else { next };
        let Some(detail) = self.detail.as_mut() else {
            return false;
        };
        if !detail.move_episode(forward) {
            // 到头了只给一句提示，不动当前集：重新起播会打断正在看的内容。
            self.player_notice(if forward {
                pholix_ui::t!("player.no_next_episode")
            } else {
                pholix_ui::t!("player.no_prev_episode")
            });
            return false;
        }
        self.play_selected()
    }
    /// 选集倒序开关：立即反转当前详情剧集并写回历史。
    pub(crate) fn toggle_rev_sort(&mut self) -> bool {
        if self.player_from_live || self.screen != Screen::Player {
            return false;
        }
        let Some(detail) = self.detail.as_mut() else {
            return false;
        };
        self.rev_sort = !self.rev_sort;
        detail.reverse_episodes();
        let rev = self.rev_sort;
        self.persist_history(|record| record.rev_sort = rev);
        self.subtitle_note = if rev {
            pholix_ui::t!("player.episodes_sorted_desc")
        } else {
            pholix_ui::t!("player.episodes_sorted_asc")
        }
        .to_owned();
        true
    }
    /// 倒序播放开关：后续下一集/预取方向反转并写回历史。
    pub(crate) fn toggle_rev_play(&mut self) -> bool {
        if self.player_from_live || self.screen != Screen::Player {
            return false;
        }
        if self.detail.is_none() {
            return false;
        }
        self.rev_play = !self.rev_play;
        let rev = self.rev_play;
        self.persist_history(|record| record.rev_play = rev);
        self.subtitle_note = if rev {
            pholix_ui::t!("player.play_desc_on")
        } else {
            pholix_ui::t!("player.play_asc_on")
        }
        .to_owned();
        true
    }
    /// 倍速步进，限制在 0.25x–4x。
    pub(crate) fn change_rate(&mut self, delta: f32) -> bool {
        let Some(clip) = self.media.as_ref() else {
            return false;
        };
        let rate = (clip.rate() + delta).clamp(RATE_MIN, RATE_MAX);
        clip.set_rate(rate);
        self.play_rate = rate;
        self.settings.set_speed(rate);
        self.record_speed(rate);
        self.persist_play_prefs();
        true
    }
    /// 长按画面的倍速档位。
    pub(crate) fn hold_speed_rate(&self) -> f32 {
        self.settings.speed_long_press()
    }
    /// 设定长按倍速档位并落盘；返回是否变化。
    pub(crate) fn set_player_hold_speed(&mut self, rate: f32) -> bool {
        let rate = pholix_feature_settings::clamp_hold_speed(rate);
        if (self.settings.speed_long_press() - rate).abs() < f32::EPSILON {
            return false;
        }
        self.settings.set_speed_long_press(rate);
        save_settings(self.settings.settings());
        self.player_notice(pholix_ui::tf!(
            "player.hold_speed_set",
            ("speed", &super::view::rate_label(rate))
        ));
        true
    }
    /// 直接选定倍速（滑杆旁的常用档位），写入默认设置与历史。
    pub(crate) fn set_player_rate(&mut self, rate: f32) -> bool {
        let Some(clip) = self.media.as_ref() else {
            return false;
        };
        let rate = rate.clamp(RATE_MIN, RATE_MAX);
        clip.set_rate(rate);
        self.play_rate = rate;
        self.settings.set_speed(rate);
        self.record_speed(rate);
        self.persist_play_prefs();
        true
    }
    /// 倍速滑杆拖动中：只改播放器，不落盘，松手再提交。
    pub(crate) fn preview_player_rate(&mut self, rate: f32) -> bool {
        let Some(clip) = self.media.as_ref() else {
            return false;
        };
        let rate = rate.clamp(RATE_MIN, RATE_MAX);
        let rate = (rate * 10.0).round() / 10.0;
        if (clip.rate() - rate).abs() < 0.01 {
            return false;
        }
        clip.set_rate(rate);
        self.play_rate = rate;
        true
    }
    /// 倍速滑杆松手：把当前倍速写入默认设置与历史。
    pub(crate) fn commit_player_rate(&mut self) {
        let Some(clip) = self.media.as_ref() else {
            return;
        };
        let rate = clip.rate();
        self.settings.set_speed(rate);
        self.record_speed(rate);
        self.persist_play_prefs();
    }
    /// 快退/快进：按秒相对跳转，结果夹在 0 与总时长之间。
    pub(crate) fn seek_by(&mut self, seconds: f64) -> bool {
        let Some(clip) = self.media.as_ref() else {
            return false;
        };
        let mut target = (clip.time() + seconds).max(0.0);
        if let Some(duration) = clip.duration().filter(|duration| *duration > 0.0) {
            target = target.min(duration);
        }
        clip.seek(target);
        true
    }
    /// 倍速按钮：在主流常用档位之间循环（0.5 → 0.75 → 1 → 1.25 → 1.5 → 2 → 3）。
    pub(crate) fn cycle_rate(&mut self) -> bool {
        const SPEEDS: [f32; 8] = pholix_feature_settings::SPEED_PRESETS;
        let Some(clip) = self.media.as_ref() else {
            return false;
        };
        let current = clip.rate();
        let next = SPEEDS
            .iter()
            .copied()
            .find(|speed| *speed > current + 0.01)
            .unwrap_or(SPEEDS[0]);
        clip.set_rate(next);
        self.play_rate = next;
        self.settings.set_speed(next);
        self.record_speed(next);
        self.persist_play_prefs();
        true
    }
    /// 用户视角的静音状态。
    pub(crate) fn player_muted(&self) -> bool {
        self.media.as_ref().is_some_and(rune::Player::muted)
    }
    /// 用户视角的播放器增益（0..1）；没有播放器时为 1.0。
    pub(crate) fn player_volume(&self) -> f32 {
        self.media.as_ref().map_or(1.0, rune::Player::volume)
    }
    /// 刷新缓存的系统媒体音量（起播与手势起手时调用；非 Android 平台为空操作）。
    pub(crate) fn refresh_system_volume(&mut self) {
        if pholix_platform::system::volume_supported()
            && let Some(volume) = pholix_platform::system::media_volume()
        {
            self.system_volume = volume;
        }
    }
    /// 当前生效的输出音量（0..1）：Android 取系统媒体音量，其余平台取播放器增益。
    pub(crate) fn output_volume(&self) -> f32 {
        if pholix_platform::system::volume_supported() {
            self.system_volume.clamp(0.0, 1.0)
        } else {
            self.player_volume().clamp(0.0, 1.0)
        }
    }
    /// 设置输出音量：Android 直接改系统媒体音量（顺带解除静音），其余平台改播放器增益。
    pub(crate) fn set_output_volume(&mut self, volume: f32) -> bool {
        if self.media.is_none() {
            return false;
        }
        let volume = volume.clamp(0.0, 1.0);
        if pholix_platform::system::volume_supported() {
            self.system_volume = volume;
            let _ = pholix_platform::system::set_media_volume(volume);
            if volume > 0.0 {
                self.set_player_muted(false);
            }
            return true;
        }
        self.set_player_volume(volume)
    }
    /// 手势起手时的亮度基准（0..1）：已改过亮度取当前应用亮度，否则取系统当前亮度；
    /// 没有系统亮度接口的平台以 1.0（画面最亮）为基准。
    pub(crate) fn brightness_base(&self) -> f32 {
        if self.player_brightness_overridden {
            return self.player_brightness;
        }
        pholix_platform::system::screen_brightness().unwrap_or(1.0)
    }
    /// 应用亮度（0..1 绝对亮度）：支持系统亮度的平台写窗口/屏幕亮度，其余平台用舞台遮罩。
    pub(crate) fn apply_player_brightness(&mut self, brightness: f32) {
        self.player_brightness = brightness.clamp(0.0, 1.0);
        self.player_brightness_overridden = true;
        // 用户主动调：可高可低，直接生效。
        if pholix_platform::system::brightness_supported() {
            let _ =
                pholix_platform::system::set_screen_brightness(self.player_brightness.max(0.01));
        }
    }

    /// 系统自动亮度变化时跟随：**只在系统变亮时采用**，变暗时保持用户设定。
    ///
    /// 不能简单地取 max：那会让用户自己也没法把亮度调低。
    pub(crate) fn follow_system_brightness(&mut self, system: f32) -> bool {
        // 平台判断放最后：这段纯状态迁移要能在单测里跑。
        if !self.player_brightness_overridden || system <= self.player_brightness + 0.01 {
            return false;
        }
        // 系统比当前更亮：跟着变亮，并把基准一起抬起来，
        // 下次手势拖动从这个新亮度继续。
        self.player_brightness = system.clamp(0.0, 1.0);
        if pholix_platform::system::brightness_supported() {
            let _ = pholix_platform::system::set_screen_brightness(self.player_brightness);
        }
        true
    }
    /// 切换静音；没有播放器时返回 `false`。
    pub(crate) fn toggle_player_mute(&mut self) -> bool {
        if self.media.is_none() {
            return false;
        }
        let muted = !self.player_muted();
        self.set_player_muted(muted)
    }
    /// 设置静音；没有播放器时返回 `false`。
    pub(crate) fn set_player_muted(&mut self, muted: bool) -> bool {
        if self.media.is_none() {
            return false;
        }
        if let Some(clip) = self.media.as_ref() {
            clip.set_muted(muted);
        }
        true
    }
    /// 设置音量并决定是否顺带解除静音；没有播放器时返回 `false`。
    pub(crate) fn apply_player_volume(&mut self, volume: f32, unmute: bool) -> bool {
        if self.media.is_none() {
            return false;
        }
        let volume = volume.clamp(0.0, 1.0);
        let Some(clip) = self.media.as_ref() else {
            return false;
        };
        clip.set_volume(volume);
        if unmute && clip.muted() && volume > 0.0 {
            clip.set_muted(false);
        }
        true
    }
    /// 音量滑块直接设值；拖动时顺带解除静音。
    pub(crate) fn set_player_volume(&mut self, volume: f32) -> bool {
        self.apply_player_volume(volume, true)
    }
    /// 调音量并落盘；返回是否已开始播放。
    pub(crate) fn adjust_player_volume(&mut self, delta: f32) -> bool {
        if self.media.is_none() {
            return false;
        }
        let next = self.output_volume() + delta;
        self.set_output_volume(next);
        self.persist_volume();
        true
    }
    pub(crate) fn persist_volume(&mut self) {
        if self.media.is_none() || pholix_platform::system::volume_supported() {
            return;
        }
        self.settings
            .set_volume((self.player_volume() * 100.0).round() as u8);
        save_settings(self.settings.settings());
    }
    /// 把播放页的开关写回偏好文件（倍速由 `change_rate`/遥控命令单独落盘）。
    pub(crate) fn persist_play_prefs(&mut self) {
        self.settings.set_playing(self.danmaku_on, self.subtitle_on);
        save_settings(self.settings.settings());
    }
    /// 设置播完后的播放模式；单集循环同步到当前播放器，下一集起播沿用。
    pub(crate) fn set_play_mode(&mut self, mode: PlayMode) -> bool {
        if self.play_mode == mode {
            return false;
        }
        self.play_mode = mode;
        if let Some(clip) = self.media.as_ref() {
            clip.set_looping(mode == PlayMode::RepeatOne);
        }
        true
    }
    /// 选中播放模式并轻提示。
    pub(crate) fn select_play_mode(&mut self, mode: PlayMode) -> bool {
        if !self.set_play_mode(mode) {
            return false;
        }
        self.player_notice(pholix_ui::tf!(
            "player.mode_changed",
            ("mode", &mode.label())
        ));
        true
    }
    /// 按「自动连播 → 单集循环 → 播完停止」循环切换并轻提示。
    pub(crate) fn cycle_play_mode(&mut self) -> bool {
        let next = match self.play_mode {
            PlayMode::Auto => PlayMode::RepeatOne,
            PlayMode::RepeatOne => PlayMode::Stop,
            PlayMode::Stop => PlayMode::Auto,
        };
        self.select_play_mode(next)
    }
    /// 从头重播当前剧集：回到开头并播放。
    pub(crate) fn replay_player(&mut self) -> bool {
        let Some(clip) = self.media.as_ref() else {
            return false;
        };
        clip.seek(0.0);
        clip.play();
        self.player_notice(pholix_ui::t!("player.replayed"));
        true
    }
    /// 片尾自动下一集；没有下一集时留在播放页。
    pub(crate) fn play_next_episode(&mut self) -> bool {
        if self.player_from_live {
            return false;
        }
        let forward = !self.rev_play;
        let Some(detail) = self.detail.as_mut() else {
            return false;
        };
        if !detail.move_episode(forward) {
            return false;
        }
        self.play_selected()
    }
    /// 播放页右上角五角星：收藏/取消收藏当前播放的作品，并以轻提示反馈。
    pub(crate) fn toggle_player_favorite(&mut self) -> bool {
        if self.player_from_live || self.history_key.is_empty() {
            return false;
        }
        let key = self.history_key.clone();
        let toggled = if let Some(detail) = self.detail.as_ref()
            && pholix_core::browse::work_key(detail.vod()) == key
        {
            let vod = detail.vod().clone();
            let site = self.current_site.clone();
            self.toggle_vod_favorite(&vod, site.as_ref())
        } else {
            let Some(record) = self.history_db.load(&key) else {
                return false;
            };
            let vod = pholix_core::model::Vod {
                vod_id: record.vod_id.clone().unwrap_or_default(),
                vod_name: record.vod_name.clone().unwrap_or_default(),
                vod_pic: record.vod_pic.clone().unwrap_or_default(),
                vod_year: record.vod_year.clone().unwrap_or_default(),
                type_name: record.type_name.clone().unwrap_or_default(),
                ..pholix_core::model::Vod::default()
            };
            if vod.vod_id.is_empty() || vod.vod_name.is_empty() {
                return false;
            }
            let site = self.current_site.clone();
            self.toggle_vod_favorite(&vod, site.as_ref())
        };
        let Some(favorite) = toggled else {
            return false;
        };
        self.player_notice(if favorite {
            pholix_ui::t!("player.favorite_added")
        } else {
            pholix_ui::t!("player.favorite_removed")
        });
        true
    }
    /// 字幕样式浮层开关。
    pub(crate) fn toggle_player_subtitle_style(&mut self) -> bool {
        if self.screen != Screen::Player {
            return false;
        }
        self.player_subtitle_style = !self.player_subtitle_style;
        self.note_player_interaction();
        true
    }
    /// 字幕样式浮层的字号/位置/颜色/背景改动：写设置并落盘。
    pub(crate) fn set_player_subtitle_style(&mut self, change: SubtitleStyleChange) -> bool {
        if self.screen != Screen::Player {
            return false;
        }
        let defaults = pholix_feature_settings::Settings::default();
        match change {
            SubtitleStyleChange::Size(size) => self.settings.set_subtitle_size(size),
            SubtitleStyleChange::Bottom(bottom) => self.settings.set_subtitle_bottom(bottom),
            SubtitleStyleChange::Color(color) => self.settings.set_subtitle_color(color),
            SubtitleStyleChange::Background(on) => self.settings.set_subtitle_background(on),
            SubtitleStyleChange::Edge(edge) => self.settings.set_subtitle_edge(edge),
            SubtitleStyleChange::FontPick => {
                self.pending_font_pick = Some(FontSlot::Subtitle);
                return true;
            }
            SubtitleStyleChange::FontReset => {
                let mut prefs = self.settings.settings();
                prefs.subtitle_font_file.clear();
                self.settings.replace_settings(prefs);
                self.subtitle_font_family = None;
                self.player_notice(pholix_ui::t!("player.subtitle_style_font_reset"));
            }
            SubtitleStyleChange::Reset => {
                self.settings.set_subtitle_size(defaults.subtitle_size);
                self.settings.set_subtitle_bottom(defaults.subtitle_bottom);
                self.settings.set_subtitle_color(defaults.subtitle_color);
                self.settings
                    .set_subtitle_background(defaults.subtitle_background);
                self.settings.set_subtitle_edge(defaults.subtitle_edge);
                // 连字体一起恢复为内置。
                let mut prefs = self.settings.settings();
                prefs.subtitle_font_file.clear();
                self.settings.replace_settings(prefs);
                self.subtitle_font_family = None;
                self.player_notice(pholix_ui::t!("player.subtitle_style_reset"));
            }
        }
        save_settings(self.settings.settings());
        true
    }
    /// 画质浮层开关；打开时收起其他播放页浮层。
    pub(crate) fn toggle_player_grade_sheet(&mut self) -> bool {
        if self.screen != Screen::Player {
            return false;
        }
        let open = !self.player_grade_sheet;
        self.player_grade_sheet = open;
        if open {
            self.player_info = false;
            self.player_subtitle_style = false;
            self.player_danmaku_style = false;
            self.player_skip_sheet = false;
        }
        self.note_player_interaction();
        true
    }
    /// 画质浮层改动：写设置、落盘，并立刻应用到当前播放器。
    pub(crate) fn set_player_grade(&mut self, change: GradeChange) -> bool {
        if self.screen != Screen::Player {
            return false;
        }
        match change {
            GradeChange::Level(index, level) => self.settings.set_grade(index, level),
            GradeChange::Reset => {
                self.settings.reset_grade();
                self.player_notice(pholix_ui::t!("player.grade_reset_done"));
            }
        }
        if let Some(clip) = &self.media {
            apply_grade(clip, &self.settings);
        }
        save_settings(self.settings.settings());
        true
    }
    /// 弹幕样式浮层开关。
    pub(crate) fn toggle_player_danmaku_style(&mut self) -> bool {
        if self.screen != Screen::Player {
            return false;
        }
        self.player_danmaku_style = !self.player_danmaku_style;
        self.note_player_interaction();
        true
    }
    /// 弹幕样式浮层的字号/透明度/屏显秒数/显示开关改动：写设置并落盘。
    pub(crate) fn set_player_danmaku_style(&mut self, change: DanmakuStyleChange) -> bool {
        if self.screen != Screen::Player {
            return false;
        }
        let defaults = pholix_feature_settings::Settings::default();
        match change {
            DanmakuStyleChange::Scale(scale) => self.settings.set_danmaku_scale(scale),
            DanmakuStyleChange::Alpha(alpha) => self.settings.set_danmaku_alpha(alpha),
            DanmakuStyleChange::Seconds(seconds) => self.settings.set_danmaku_seconds(seconds),
            DanmakuStyleChange::Show(0, on) => self.settings.set_danmaku_show_scroll(on),
            DanmakuStyleChange::Show(1, on) => self.settings.set_danmaku_show_top(on),
            DanmakuStyleChange::Show(_, on) => self.settings.set_danmaku_show_bottom(on),
            DanmakuStyleChange::Edge(edge) => self.settings.set_danmaku_edge(edge),
            DanmakuStyleChange::Bold(on) => self.settings.set_danmaku_bold(on),
            DanmakuStyleChange::Reset => {
                self.settings.set_danmaku_scale(defaults.danmaku_scale);
                self.settings.set_danmaku_alpha(defaults.danmaku_alpha);
                self.settings.set_danmaku_seconds(defaults.danmaku_seconds);
                self.settings
                    .set_danmaku_show_scroll(defaults.danmaku_show_scroll);
                self.settings
                    .set_danmaku_show_top(defaults.danmaku_show_top);
                self.settings
                    .set_danmaku_show_bottom(defaults.danmaku_show_bottom);
                self.settings.set_danmaku_edge(defaults.danmaku_edge);
                self.settings.set_danmaku_bold(defaults.danmaku_bold);
                self.player_notice(pholix_ui::t!("player.danmaku_style_reset"));
            }
        }
        save_settings(self.settings.settings());
        true
    }
    /// 播放信息浮层开关。
    pub(crate) fn toggle_player_info(&mut self) -> bool {
        if self.screen != Screen::Player {
            return false;
        }
        self.player_info = !self.player_info;
        self.note_player_interaction();
        true
    }
    /// 播放页轻提示：下一帧起算，1.8 秒后自动消失。
    pub(crate) fn player_notice(&mut self, text: impl Into<String>) {
        self.player_notice = Some(PlayerNotice {
            text: text.into(),
            until: None,
        });
    }
    /// 定时关闭：`0` 取消，其余为分钟数；从下一帧起倒计时，到期暂停。
    pub(crate) fn set_player_sleep(&mut self, minutes: u16) -> bool {
        if self.screen != Screen::Player {
            return false;
        }
        self.note_player_interaction();
        if minutes == 0 {
            if self.player_sleep_minutes.take().is_none() {
                return false;
            }
            self.player_sleep_at = None;
            self.player_sleep_remaining = None;
            self.player_notice(pholix_ui::t!("player.sleep_off_notice"));
        } else {
            self.player_sleep_minutes = Some(minutes);
            self.player_sleep_at = None;
            self.player_sleep_remaining = Some(u64::from(minutes) * 60);
            self.player_notice(pholix_ui::tf!(
                "player.sleep_started",
                ("minutes", &minutes)
            ));
        }
        true
    }
    /// 每帧推进轻提示与定时关闭倒计时；到期暂停播放。返回状态是否变化。
    pub(crate) fn tick_player_overlays(&mut self, now: f64) -> bool {
        let mut dirty = false;
        if let Some(notice) = self.player_notice.as_mut() {
            let until = *notice.until.get_or_insert(now + 1.8);
            if now >= until {
                self.player_notice = None;
                dirty = true;
            }
        }
        if let Some(minutes) = self.player_sleep_minutes {
            let at = *self
                .player_sleep_at
                .get_or_insert(now + f64::from(minutes) * 60.0);
            let remaining = (at - now).max(0.0).ceil() as u64;
            if self.player_sleep_remaining != Some(remaining) {
                self.player_sleep_remaining = Some(remaining);
                dirty = true;
            }
            if now >= at {
                self.player_sleep_minutes = None;
                self.player_sleep_at = None;
                self.player_sleep_remaining = None;
                if let Some(clip) = self.media.as_ref() {
                    clip.pause();
                }
                self.player_notice(pholix_ui::t!("player.sleep_done"));
                dirty = true;
            }
        }
        dirty
    }
    /// 播放页锁屏：锁定后隐藏控件并忽略画面手势，只留右上角解锁按钮。
    pub(crate) fn toggle_player_lock(&mut self, tx: &mut Tx) -> bool {
        if self.screen != Screen::Player {
            return false;
        }
        self.player_locked = !self.player_locked;
        self.player_more = false;
        self.player_volume_open = false;
        if self.player_locked {
            self.player_controls_visible = false;
        } else {
            self.note_player_interaction();
        }
        tx.request_poll();
        true
    }
    /// 播放页右上角旋转：iOS 改系统支持方向，Android 请求 Activity 方向，桌面/Web 旋转画面 90°。
    pub(crate) fn rotate_player(&mut self, tx: &mut Tx) -> bool {
        if self.screen != Screen::Player {
            return false;
        }
        self.note_player_interaction();
        if cfg!(target_os = "ios") {
            let landscape = next_player_landscape(self.player_landscape);
            self.player_landscape = Some(landscape);
            let orientations = if landscape {
                rune::Orientations::LANDSCAPE
            } else {
                rune::Orientations::PORTRAIT
            };
            tx.set_system_chrome(rune::SystemChrome::new().orientations(orientations));
        } else if cfg!(target_os = "android") {
            let landscape = next_player_landscape(self.player_landscape);
            let previous = self.player_landscape;
            self.player_landscape = Some(landscape);
            if pholix_platform::orientation::set_landscape(Some(landscape)).is_err() {
                self.player_landscape = previous;
                self.player_notice(pholix_ui::t!("player.rotate_failed"));
                return false;
            }
        } else {
            self.player_rotation = (self.player_rotation + 1) % 4;
        }
        tx.request_poll();
        true
    }
    /// 离开播放页：清掉锁屏、长按倍速、亮度、旋转与拖动预览，并恢复系统方向；返回是否有改动。
    pub(crate) fn reset_player_overlays(&mut self, tx: &mut Tx) -> bool {
        let dirty = self.player_locked
            || self.player_speed_hold.is_some()
            || (self.player_brightness - 1.0).abs() > f32::EPSILON
            || self.player_brightness_overridden
            || self.player_rotation != 0
            || self.player_landscape.is_some()
            || self.drag_axis.is_some()
            || self.seek_preview.is_some()
            || self.player_info
            || self.player_subtitle_style
            || self.player_danmaku_style
            || self.player_skip_sheet
            || self.player_sleep_minutes.is_some()
            || self.player_sleep_at.is_some()
            || self.player_sleep_remaining.is_some()
            || self.player_notice.is_some();
        self.player_locked = false;
        self.player_speed_hold = None;
        if self.player_brightness_overridden {
            let _ = pholix_platform::system::clear_screen_brightness();
            self.player_brightness_overridden = false;
        }
        self.player_brightness = 1.0;
        self.player_rotation = 0;
        self.drag_axis = None;
        self.drag_level_brightness = 0.5;
        self.drag_level_volume = 0.5;
        self.seek_preview = None;
        self.player_info = false;
        self.player_subtitle_style = false;
        self.player_danmaku_style = false;
        self.player_grade_sheet = false;
        self.player_skip_sheet = false;
        self.player_skip_error = None;
        self.player_sleep_minutes = None;
        self.player_sleep_at = None;
        self.player_sleep_remaining = None;
        self.player_notice = None;
        if self.player_landscape.take().is_some() {
            restore_system_orientation(tx, self.app_landscape);
        }
        dirty
    }
}

/// 全屏时该用哪个方向：跟着片源长宽比走。
///
/// 宽画面（横屏片）横屏全屏；竖画面（竖屏短剧）竖屏全屏，不一律横屏；
/// 尺寸未知时按横屏，这是大多数片源的默认。
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(super) fn fullscreen_landscape(natural: Option<(u32, u32)>) -> bool {
    natural.is_none_or(|(width, height)| width > height)
}

/// 当前生效音频轨在列表中的下标：优先匹配 `active`，其次默认轨，最后第一条。
pub(super) fn audio_track_position(
    tracks: &[rune::AudioTrackInfo],
    active: Option<u64>,
) -> Option<usize> {
    if tracks.is_empty() {
        return None;
    }
    active
        .and_then(|id| tracks.iter().position(|track| track.id == id))
        .or_else(|| tracks.iter().position(|track| track.is_default))
        .or(Some(0))
}

/// 下一条要切换到的音频轨 ID；不足两条时返回 `None`。
pub(super) fn next_audio_track_id(
    tracks: &[rune::AudioTrackInfo],
    active: Option<u64>,
) -> Option<u64> {
    if tracks.len() < 2 {
        return None;
    }
    let current = audio_track_position(tracks, active)?;
    tracks
        .get((current + 1) % tracks.len())
        .map(|track| track.id)
}

/// 多条音频轨时的按钮文案：轨名优先 `label`，其次 `language`，都没有则只显示序号。
pub(super) fn audio_track_label_for(
    tracks: &[rune::AudioTrackInfo],
    active: Option<u64>,
) -> Option<String> {
    if tracks.len() < 2 {
        return None;
    }
    let position = audio_track_position(tracks, active)?;
    let index = position + 1;
    let total = tracks.len();
    let name = tracks.get(position).and_then(|track| {
        track
            .label
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .or_else(|| {
                track
                    .language
                    .as_deref()
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
            })
    });
    Some(match name {
        Some(name) => pholix_ui::tf!(
            "player.audio_track_named",
            ("index", &index),
            ("total", &total),
            ("name", &name)
        ),
        None => pholix_ui::tf!("player.audio_track_n", ("index", &index), ("total", &total)),
    })
}

/// 下一次点击旋转要请求的方向：已请求横屏就回竖屏，未请求或已回竖屏就去横屏。
///
/// 不读窗口尺寸：`rune::memo::window_size()` 只在视图构建内可读，轮询里恒为 `None`，
/// 拿默认值判断会把竖屏手机永远判成横屏、每次旋转都只请求竖屏。
pub(super) fn next_player_landscape(current: Option<bool>) -> bool {
    !matches!(current, Some(true))
}

/// 把设置里的四档画质翻译成 Rune 的 [`rune::media::grade::GradeChain`] 挂到播放器上。
///
/// 四项全为标准档时传 `None`：Rune 对 `None` 是零成本旁路，Windows 上也保持
/// DirectComposition 视频层；任何一项偏离标准就启用主调色级（PrimaryGrade）。
pub(crate) fn apply_grade(clip: &Player, settings: &pholix_feature_settings::SettingsState) {
    let [exposure, contrast, saturation, temperature] = settings.grade();
    if settings.grade_is_identity() {
        clip.set_grade_chain(None);
        return;
    }
    let mut primary = rune::media::grade::PrimaryGrade::identity();
    // 曝光：标准 ±1 档按 ±0.5 EV（约 1.41 倍亮度），是观感明显但不刺眼的步长。
    if exposure != 1 {
        primary = primary.with_exposure(if exposure == 2 { 0.5 } else { -0.5 });
    }
    if contrast != 1 {
        primary = primary.with_contrast(if contrast == 2 { 1.2 } else { 0.8 });
    }
    if saturation != 1 {
        primary = primary.with_saturation(if saturation == 2 { 1.4 } else { 0.0 });
    }
    if temperature != 1 {
        primary = primary.with_temperature(if temperature == 2 { 0.2 } else { -0.2 });
    }
    clip.set_grade_chain(Some(
        rune::media::grade::GradeChain::new()
            .with_stage(rune::media::grade::GradeStage::Primary(primary)),
    ));
}

/// 画质浮层的改动：某一档位或全部恢复标准。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GradeChange {
    Level(usize, u8),
    Reset,
}

/// 字幕样式浮层的一次改动。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SubtitleStyleChange {
    Size(u8),
    Bottom(u8),
    Color(u8),
    Background(bool),
    Edge(u8),
    FontPick,
    FontReset,
    Reset,
}

/// 弹幕样式浮层的一次改动。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DanmakuStyleChange {
    Scale(u8),
    Alpha(u8),
    Seconds(u8),
    /// 第一项：`0` 滚动、`1` 顶部、`2` 底部。
    Show(u8, bool),
    Edge(u8),
    Bold(bool),
    Reset,
}

/// 离开播放页时恢复系统方向：iOS 交还系统默认，Android 解除方向锁定。
#[cfg(target_os = "ios")]
fn restore_system_orientation(tx: &mut Tx, _app_landscape: Option<bool>) {
    tx.set_system_chrome(rune::SystemChrome::new());
}

#[cfg(not(target_os = "ios"))]
fn restore_system_orientation(tx: &mut Tx, app_landscape: Option<bool>) {
    #[cfg(target_os = "android")]
    {
        let _ = tx;
        // 回到 app 自己的方向，而不是交还系统旋转：app 内方向是 app 说了算。
        let _ = pholix_platform::orientation::set_landscape(app_landscape);
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (tx, app_landscape);
    }
}
