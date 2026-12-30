//! 播放页自解码 PCM 会话接线：起播/换集登记、每帧同步与失败回退。

use super::*;
use crate::pcm::{PcmEvent, PcmSession};
use std::sync::mpsc::TryRecvError;

impl AppState {
    /// 清掉当前 PCM 会话与播放源登记（换集、离开播放页时调用）。
    pub(crate) fn clear_pcm(&mut self) {
        self.stop_pcm_session(false);
        self.pcm_source = None;
        self.pcm_failed.clear();
        self.pcm_muted = false;
        self.pcm_volume = 1.0;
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

    /// 关闭会话；`restore_audio` 为真且会话已接管声音时，把用户音量/静音写回平台播放器。
    pub(crate) fn stop_pcm_session(&mut self, restore_audio: bool) {
        let Some(mut session) = self.pcm.take() else {
            return;
        };
        let ready = session.is_ready();
        session.close();
        if restore_audio
            && ready
            && let Some(clip) = self.media.as_ref()
        {
            clip.set_volume(self.pcm_volume.clamp(0.0, 1.0));
            clip.set_muted(self.pcm_muted);
        }
        self.pcm_output_playing = false;
        self.audio_effect.set_available(false);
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
                self.stop_pcm_session(false);
                dirty = true;
            }
            return dirty;
        }
        // 2. 倍速不在 1x：PCM 不做变速，回退平台音频；回到 1x 再自动打开。
        if (rate - 1.0).abs() > 0.01 {
            if self.pcm.is_some() {
                self.stop_pcm_session(true);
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
                self.pcm_muted = clip.muted();
                self.pcm_volume = clip.volume();
                clip.set_muted(true); // 平台只留画面与时间轴
            }
            self.apply_pcm_eq();
            self.apply_pcm_output();
            player.output().pause();
            self.pcm_output_playing = false;
            self.audio_effect.set_available(true);
            dirty = true;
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
            self.stop_pcm_session(true);
            if !url.is_empty() {
                self.pcm_failed = url;
            }
            return true;
        }
        // 5. 同步进度/播放态、音量与静音到 PCM。
        let (target_ms, playing) = self.media.as_ref().map_or((0, false), |clip| {
            let time = (clip.time().max(0.0) * 1000.0).round() as u64;
            (time, clip.state() == rune::PlayerState::Playing)
        });
        let volume = self.pcm_volume.clamp(0.0, 1.0);
        let muted = self.pcm_muted;
        let was_playing = self.pcm_output_playing;
        let mut output_playing = false;
        if let Some(session) = self.pcm.as_ref() {
            session.control().set_target(target_ms);
            session.control().set_playing(playing);
            if let Some(player) = session.player() {
                let output = player.output();
                output.set_volume(volume);
                output.set_muted(muted);
                if playing && !was_playing {
                    output.play();
                    output_playing = true;
                } else if !playing && was_playing {
                    output.pause();
                } else {
                    output_playing = was_playing;
                }
            }
        }
        self.pcm_output_playing = output_playing;
        dirty
    }
}
