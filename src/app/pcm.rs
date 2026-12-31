//! 播放页自解码 PCM 会话接线：起播/换集登记、每帧同步与失败回退。

use super::*;
use crate::pcm::{
    PCM_FADE_MS, PCM_MIN_QUEUED_MS, PCM_SETTLE_MS, PCM_STALL_MS, PCM_STARVE_MS, PCM_VIDEO_START_MS,
    PcmEvent, PcmSession,
};

/// 视频是否已经"真的在播"：上屏画面时间推进了 [`PCM_VIDEO_START_MS`] 才算。
///
/// 视频还没出画就先放音频、等视频起播再重新对齐，用户听到的是"先有声、然后断一下"，
/// 这正是起播断续的来源，所以音频必须等画面自己走起来。回退/重播或大幅跳转（seek）
/// 都会重新计时，音频等新画面落地后再出声。
pub(crate) fn video_steady(
    playing: bool,
    presented: f64,
    last: &mut f64,
    from: &mut Option<f64>,
) -> bool {
    if !playing {
        // 暂停期间记得住画面位置，恢复时不用重新等；回退只由"播放中倒退"触发。
        *last = presented;
        return false;
    }
    let rewound = presented + 0.05 < *last;
    let jumped = presented - *last > 0.75;
    if rewound || jumped || from.is_none() {
        *from = Some(presented);
    }
    *last = presented;
    from.is_some_and(|start| presented - start >= PCM_VIDEO_START_MS as f64 / 1000.0)
}
use std::sync::mpsc::TryRecvError;

impl AppState {
    /// 清掉当前 PCM 会话与播放源登记（换集、离开播放页时调用）。
    pub(crate) fn clear_pcm(&mut self) {
        self.stop_pcm_session();
        self.pcm_source = None;
        self.pcm_failed.clear();
        self.pcm_muted = false;
        self.pcm_volume = 1.0;
        self.pcm_rendered = 0;
        self.pcm_stall_at = None;
        self.pcm_starve_at = None;
        self.pcm_settle_at = None;
        self.pcm_owned = false;
        self.pcm_gain = 1.0;
        self.pcm_gain_at = None;
        self.pcm_video_pos = 0.0;
        self.pcm_video_from = None;
    }

    /// 起播新源后调用：登记直连 http(s) 的点播源并尝试开启会话。
    pub(crate) fn begin_pcm(
        &mut self,
        source: &str,
        header: &std::collections::BTreeMap<String, String>,
    ) {
        self.clear_pcm();
        let remote = source.starts_with("http://") || source.starts_with("https://");
        if self.player_from_live || !remote {
            return;
        }
        self.pcm_source = Some((source.to_owned(), header.clone()));
        self.maybe_start_pcm();
    }

    /// 满足条件时起一个后台解码会话。
    fn maybe_start_pcm(&mut self) {
        if !self.pcm_auto || self.pcm.is_some() {
            return;
        }
        let Some((url, headers)) = self.pcm_source.clone() else {
            return;
        };
        if self.pcm_failed == url {
            return;
        }
        let Some(clip) = self.media.as_ref() else {
            return;
        };
        if (clip.rate() - 1.0).abs() > 0.01 || matches!(clip.state(), rune::PlayerState::Failed(_))
        {
            return;
        }
        let start_ms = (clip.time().max(0.0) * 1000.0).round() as u64;
        let session = PcmSession::start(url, headers, start_ms);
        session.control().set_playing(false);
        self.pcm = Some(session);
        self.pcm_output_playing = false;
    }

    /// 关闭会话并把声音还给平台播放器：接管过的增益立刻恢复成用户音量。
    pub(crate) fn stop_pcm_session(&mut self) {
        let Some(mut session) = self.pcm.take() else {
            return;
        };
        session.close();
        if self.pcm_owned || self.pcm_gain < 1.0 {
            self.pcm_owned = false;
            self.pcm_gain = 1.0;
            self.apply_platform_gain();
        }
        self.pcm_output_playing = false;
        self.pcm_stall_at = None;
        self.pcm_starve_at = None;
        self.pcm_settle_at = None;
        self.pcm_rendered = 0;
        self.pcm_video_pos = 0.0;
        self.pcm_video_from = None;
        self.audio_effect.set_available(false);
    }

    /// 把用户音量/静音与 PCM 增益写到平台播放器：
    /// 增益 1.0 时平台全程出声，接管后淡到 0.0（系统静音，只留画面与时间轴）。
    pub(crate) fn apply_platform_gain(&self) {
        let Some(clip) = self.media.as_ref() else {
            return;
        };
        let gain = self.pcm_gain.clamp(0.0, 1.0);
        clip.set_volume((self.pcm_volume * gain).clamp(0.0, 1.0));
        clip.set_muted(self.pcm_muted || gain <= 0.0);
    }

    /// 把当前均衡设置应用到 PCM 输出；音效面板改档后调用。
    pub(crate) fn apply_pcm_eq(&self) {
        let Some(session) = self.pcm.as_ref() else {
            return;
        };
        let Some(player) = session.player() else {
            return;
        };
        let eq = self
            .settings
            .eq_chain(session.sample_rate(), session.channels());
        player.set_eq(eq);
    }

    /// 把用户音量/静音意图写到 PCM 输出。
    pub(crate) fn apply_pcm_output(&self) {
        let Some(player) = self.pcm.as_ref().and_then(PcmSession::player) else {
            return;
        };
        player.output().set_volume(self.pcm_volume.clamp(0.0, 1.0));
        player.output().set_muted(self.pcm_muted);
    }

    /// 每帧推进：收事件、失败回退、倍速回退与进度/音量同步。
    pub(crate) fn poll_pcm(&mut self) -> bool {
        let mut dirty = false;
        // 1. 媒体已清空：关会话并忘掉来源。
        if self.media.is_none() {
            if self.pcm.is_some() || self.pcm_source.is_some() {
                self.clear_pcm();
                dirty = true;
            }
            return dirty;
        }
        let state = self.media.as_ref().map(rune::Player::state);
        let rate = self.media.as_ref().map_or(1.0, rune::Player::rate);
        // 平台播放器失败：停止出声，不自动重试。
        if matches!(state, Some(rune::PlayerState::Failed(_))) {
            if self.pcm.is_some() {
                self.stop_pcm_session();
                dirty = true;
            }
            return dirty;
        }
        // 2. 倍速不在 1x：PCM 不做变速，回退平台音频；回到 1x 再自动打开。
        if (rate - 1.0).abs() > 0.01 {
            if self.pcm.is_some() {
                self.stop_pcm_session();
                dirty = true;
            }
            return dirty;
        }
        // 3. 无会话时尝试开启（起播后、倍速回到 1x 后）。
        if self.pcm.is_none() {
            self.maybe_start_pcm();
        }
        // 4. 收事件：就绪接管，失败回退。
        let mut ready: Option<std::sync::Arc<pholix_platform::audio::PcmPlayer>> = None;
        let mut failure: Option<String> = None;
        let mut adjusted: Option<f64> = None;
        if let Some(session) = self.pcm.as_mut() {
            loop {
                match session.try_recv() {
                    Ok(PcmEvent::Ready {
                        player,
                        sample_rate,
                        channels,
                    }) => {
                        session.adopt(player, sample_rate, channels);
                        ready = session.player().cloned();
                    }
                    Ok(PcmEvent::Adjusted(drift)) => adjusted = Some(drift),
                    Ok(PcmEvent::Failed(message)) => {
                        failure = Some(message);
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        failure = Some(String::new());
                        break;
                    }
                }
            }
        }
        if let Some(player) = ready {
            if let Some(clip) = self.media.as_ref() {
                // 记下用户意图；**先不静音平台播放器**——等 PCM 真正出帧（见第 6 步），
                // 否则输出设备没声音时会变成"看着在播、其实全哑"。
                self.pcm_muted = clip.muted();
                self.pcm_volume = clip.volume();
            }
            self.pcm_rendered = 0;
            self.pcm_stall_at = None;
            self.pcm_starve_at = None;
            self.pcm_settle_at = None;
            self.pcm_owned = false;
            self.pcm_gain = 1.0;
            self.pcm_gain_at = None;
            self.apply_pcm_eq();
            self.apply_pcm_output();
            player.output().pause();
            self.pcm_output_playing = false;
            self.audio_effect.set_available(true);
            dirty = true;
        }
        if let Some(drift) = adjusted {
            let direction = if drift > 0.0 { "落后" } else { "超前" };
            self.push_log(format!(
                "pcm: 音频{direction} {:.0} ms，已细同步",
                drift.abs()
            ));
        }
        if let Some(message) = failure {
            if !message.is_empty() {
                self.push_log(format!("pcm: {message}"));
            }
            let url = self
                .pcm_source
                .as_ref()
                .map(|(url, _)| url.clone())
                .unwrap_or_default();
            self.stop_pcm_session();
            if !url.is_empty() {
                self.pcm_failed = url;
            }
            return true;
        }
        // 5. 同步进度/播放态、音量与静音到 PCM。
        // 目标用「上屏画面时间」而不是音频时钟：声音跟观众看到的画面走（唇音同步），
        // 也避免"视频没出画、音频先响，起播后再对齐"的断音。
        let (target_ms, playing) = self.media.as_ref().map_or((0, false), |clip| {
            let pos = clip
                .presented_time()
                .unwrap_or_else(|| clip.time())
                .max(0.0);
            (
                (pos * 1000.0).round() as u64,
                clip.state() == rune::PlayerState::Playing,
            )
        });
        let pos = target_ms as f64 / 1000.0;
        let steady = video_steady(
            playing,
            pos,
            &mut self.pcm_video_pos,
            &mut self.pcm_video_from,
        );
        let volume = self.pcm_volume.clamp(0.0, 1.0);
        let muted = self.pcm_muted;
        let was_playing = self.pcm_output_playing;
        let mut output_playing = false;
        if let Some(session) = self.pcm.as_ref() {
            session.control().set_target(target_ms);
            session.control().set_playing(steady);
            if let Some(player) = session.player() {
                let output = player.output();
                output.set_volume(volume);
                output.set_muted(muted);
                if steady {
                    if !was_playing {
                        // 出声之前先对齐：清缓冲 + seek 到当前画面，第一声就不偏。
                        session.control().request_resync();
                        output.play();
                        dirty = true;
                    }
                    output_playing = true;
                } else if was_playing {
                    output.pause();
                    output_playing = false;
                }
            }
        }
        self.pcm_output_playing = output_playing;
        // 6. 接管与看门狗：出帧稳定才淡出平台播放器；接管后设备停摆或缓冲空掉就回退。
        let probe = self.pcm.as_ref().and_then(|session| {
            let player = session.player()?;
            let rate = session.sample_rate();
            let queued_ms = if rate == 0 {
                0.0
            } else {
                player.latency_frames() as f64 * 1000.0 / f64::from(rate)
            };
            Some((player.rendered_frames(), queued_ms))
        });
        if let Some((rendered, queued_ms)) = probe {
            let now = now_millis();
            self.pcm_tick(now, steady, rendered, queued_ms, &mut dirty);
        }
        dirty
    }

    /// 接管判定 + 交叉淡变 + "没声音"看门狗的单步推进（`poll_pcm` 第 6 步，测试可直达）。
    ///
    /// 用户体验契约是**切换不能有空档**：
    /// 1. 平台播放器在 PCM 出帧稳定 [`PCM_SETTLE_MS`] 之前一直出声；这段窗口里出帧停顿或
    ///    缓冲见底就重置计时——用户听到的始终是连续的平台音频，没有"先静一下再出声"。
    /// 2. 稳定后才把平台音量在 [`PCM_FADE_MS`] 内淡到 0（硬切会在切换点顿一下）。
    /// 3. 接管后设备停帧超过 [`PCM_STALL_MS`] 或缓冲连续空着 [`PCM_STARVE_MS`]，立刻回退
    ///    平台音频并标记该地址失败，既不"有画面没声音"，也不反复重开。
    pub(crate) fn pcm_tick(
        &mut self,
        now: i64,
        playing: bool,
        rendered: u64,
        queued_ms: f64,
        dirty: &mut bool,
    ) {
        let dt = self
            .pcm_gain_at
            .replace(now)
            .map_or(0.0, |prev| (now - prev).clamp(0, 200) as f32);
        // 1. 稳定性：正在出帧且缓冲垫得够深，持续 PCM_SETTLE_MS 才允许接管。
        if !self.pcm_owned {
            let stable = playing && rendered > self.pcm_rendered && queued_ms >= PCM_MIN_QUEUED_MS;
            if stable {
                let since = *self.pcm_settle_at.get_or_insert(now);
                if now - since >= PCM_SETTLE_MS {
                    self.pcm_owned = true;
                }
            } else {
                self.pcm_settle_at = None;
            }
        }
        // 2. "没声音"判定只在播放态有意义：暂停时不出帧、缓冲空都是正常的。
        if playing {
            if queued_ms <= 0.0 {
                let since = *self.pcm_starve_at.get_or_insert(now);
                if now - since >= PCM_STARVE_MS {
                    self.pcm_fallback(&format!("缓冲 {PCM_STARVE_MS} ms 无数据"));
                    *dirty = true;
                    return;
                }
            } else {
                self.pcm_starve_at = None;
            }
            if rendered != self.pcm_rendered {
                self.pcm_stall_at = None;
            } else if self.pcm_owned {
                let since = *self.pcm_stall_at.get_or_insert(now);
                if now - since >= PCM_STALL_MS {
                    self.pcm_fallback(&format!("设备 {PCM_STALL_MS} ms 未出帧"));
                    *dirty = true;
                    return;
                }
            }
        } else {
            self.pcm_starve_at = None;
            self.pcm_stall_at = None;
        }
        self.pcm_rendered = rendered;
        // 3. 平台音量向目标增益推进（接管 → 0，回退 → 1），每帧至少走一小步。
        let target = if self.pcm_owned { 0.0 } else { 1.0 };
        if (self.pcm_gain - target).abs() > f32::EPSILON {
            // 既跟时间走又限制单帧幅度：大帧间隔（加载卡顿）也不会一下切完。
            let step = (dt / PCM_FADE_MS as f32).clamp(0.02, 0.12);
            self.pcm_gain = if self.pcm_gain < target {
                (self.pcm_gain + step).min(target)
            } else {
                (self.pcm_gain - step).max(target)
            };
            self.apply_platform_gain();
            *dirty = true;
        }
    }

    /// 回退平台音频：关会话、记下这个地址失败、把音量立刻还给用户。
    fn pcm_fallback(&mut self, reason: &str) {
        self.push_log(format!("pcm: {reason}，回退平台音频"));
        let url = self
            .pcm_source
            .as_ref()
            .map(|(url, _)| url.clone())
            .unwrap_or_default();
        self.stop_pcm_session();
        if !url.is_empty() {
            self.pcm_failed = url;
        }
    }
}
