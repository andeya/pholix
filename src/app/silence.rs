//! 跳过静音：后台扫一遍当前片源音轨，找出长静音段；播放命中时直接跳到静音末尾。
//!
//! Rune 的 `Player` 不暴露跳过静音的开关，
//! 这里用应用层近似：借语音转写的取流/解码链路（直连 ≤32MB 或 HLS 分段流式）解出音轨，
//! 用能量 VAD 分出语音窗，语音窗之间 ≥ [`MIN_SILENCE_MS`] 的空白就是可跳过的静音段。
//! 扫描失败或片源过大时静默降级（不跳），不影响正常播放。

use super::*;

/// 判定为可跳过静音的最短时长（毫秒）。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) const MIN_SILENCE_MS: u64 = 600;

impl AppState {
    /// 开关「跳过静音」：写设置并立刻扫描当前片源；关闭时清空扫描结果。
    pub(crate) fn toggle_skip_silence(&mut self) -> bool {
        let on = !self.settings.skip_silence();
        self.settings.set_skip_silence(on);
        save_settings(self.settings.settings());
        self.player_notice(if on {
            pholix_ui::t!("player.skip_silence_on")
        } else {
            pholix_ui::t!("player.skip_silence_off")
        });
        self.prepare_silence_scan();
        true
    }

    /// 起播或开启跳过静音时：为当前播放地址起一次后台静音扫描（同地址不重复扫）。
    pub(crate) fn prepare_silence_scan(&mut self) {
        if !self.settings.skip_silence() || self.player_from_live || self.episode_url.is_empty() {
            self.silence_gaps.clear();
            self.silence_scan_url.clear();
            self.silence_pending = None;
            return;
        }
        if self.silence_scan_url == self.episode_url {
            return;
        }
        self.silence_scan_url.clone_from(&self.episode_url);
        self.silence_gaps.clear();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let url = self.episode_url.clone();
            let headers: Vec<(String, String)> = self
                .media_headers
                .iter()
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect();
            let waker = self.wake.0.clone();
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let gaps =
                    pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
                        .ok()
                        .and_then(|client| {
                            crate::speech::silence_gaps(&client, &url, &headers, MIN_SILENCE_MS)
                                .ok()
                        })
                        .unwrap_or_default();
                let _ = tx.send(gaps);
                if let Some(waker) = waker {
                    waker();
                }
            });
            self.silence_pending = Some(rx);
        }
    }

    /// 每帧推进：接收扫描结果；播放中命中静音段就跳到段尾。返回状态是否变化。
    pub(crate) fn poll_skip_silence(&mut self) -> bool {
        let mut dirty = false;
        if let Some(rx) = self.silence_pending.take() {
            match rx.try_recv() {
                Ok(gaps) => {
                    self.silence_gaps = gaps;
                    dirty = true;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => self.silence_pending = Some(rx),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
            }
        }
        if !self.settings.skip_silence()
            || self.screen != Screen::Player
            || self.silence_gaps.is_empty()
        {
            return dirty;
        }
        let Some(clip) = self.media.as_ref() else {
            return dirty;
        };
        if clip.state() != rune::PlayerState::Playing {
            return dirty;
        }
        let time = clip.time();
        // 静音段按开始时间升序且互不重叠；二分找最后一段 start <= time。
        let index = self
            .silence_gaps
            .partition_point(|&(start, _)| start <= time);
        if let Some(&(_, end)) = index
            .checked_sub(1)
            .and_then(|index| self.silence_gaps.get(index))
            && time < end
        {
            // 只向前跳：若目标仍在同一个静音段里（浮点误差），由下一次 tick 再推。
            clip.seek(end);
            dirty = true;
        }
        dirty
    }
}
