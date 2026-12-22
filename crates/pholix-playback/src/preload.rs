//! 下一集预取计时（TV `VodPreloader`）。
//!
//! 只负责「累计播放 15 秒后允许预取」与下一集筛选；下载与播放器调用留在 app。

use pholix_core::model::Episode;

use crate::{SourceUrl, skip::TIME_UNSET, state::State};

/// 累计播放达到该时长后预取。
pub const PRELOAD_DELAY_MS: i64 = 15_000;

/// 预取计时器。
#[derive(Debug, Clone, Default)]
pub struct Preloader {
    played_ms: i64,
    playing_since_ms: i64,
    waiting: bool,
}

impl Preloader {
    /// 新计时器。
    #[must_use]
    pub fn new() -> Self {
        Self {
            played_ms: 0,
            playing_since_ms: TIME_UNSET,
            waiting: false,
        }
    }

    /// 开始一轮等待；`blocked` 时清空并停止计时。
    pub fn update(&mut self, blocked: bool) {
        self.clear();
        self.waiting = !blocked;
    }

    /// 播放/暂停切换：累计或封存已播时长。
    pub fn on_playing_changed(&mut self, playing: bool, now: i64) {
        if !self.waiting {
            return;
        }
        if self.playing_since_ms != TIME_UNSET {
            self.played_ms += now - self.playing_since_ms;
        }
        self.playing_since_ms = if playing { now } else { TIME_UNSET };
    }

    /// 播放进度变化：达到 15 秒返回 `true`（只触发一次）。
    pub fn on_time_changed(&mut self, playing: bool, now: i64) -> bool {
        if !self.waiting {
            return false;
        }
        self.on_playing_changed(playing, now);
        if self.playing_since_ms != TIME_UNSET && self.played_ms >= PRELOAD_DELAY_MS {
            self.waiting = false;
            return true;
        }
        false
    }

    /// 停止计时并归零。
    pub fn clear(&mut self) {
        self.waiting = false;
        self.played_ms = 0;
        self.playing_since_ms = TIME_UNSET;
    }

    #[must_use]
    pub fn is_waiting(&self) -> bool {
        self.waiting
    }

    #[must_use]
    pub fn played_ms(&self) -> i64 {
        self.played_ms
    }
}

/// 下一集：反向播放取上一集；已选中或已是解析地址的剧集不预取。
#[must_use]
pub fn next_episode(state: &State, rev_play: bool) -> Option<&Episode> {
    if !state.has_episode() {
        return None;
    }
    let offset = if rev_play { -1 } else { 1 };
    let episode = state.relative_episode(offset)?;
    if episode.selected || SourceUrl::is_resolved(&episode.url) {
        return None;
    }
    Some(episode)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;
    use pholix_core::model::{Flag, Vod};

    fn episode(url: &str) -> Episode {
        Episode {
            url: url.to_owned(),
            ..Episode::default()
        }
    }

    #[test]
    fn preload_fires_once_after_fifteen_seconds_of_playing() {
        let mut timer = Preloader::new();
        timer.update(false);
        assert!(timer.is_waiting());
        timer.on_playing_changed(true, 1_000);
        assert!(!timer.on_time_changed(true, 10_000));
        assert_eq!(timer.played_ms(), 9_000);
        assert!(!timer.on_time_changed(true, 15_000));
        assert_eq!(timer.played_ms(), 14_000);
        assert!(timer.on_time_changed(true, 16_001));
        assert!(!timer.is_waiting());
        assert!(!timer.on_time_changed(true, 30_000));
    }

    #[test]
    fn paused_time_does_not_count_and_blocked_clears() {
        let mut timer = Preloader::new();
        timer.update(false);
        timer.on_playing_changed(true, 1_000);
        timer.on_playing_changed(false, 6_000);
        assert_eq!(timer.played_ms(), 5_000);
        timer.on_playing_changed(true, 20_000);
        assert_eq!(timer.played_ms(), 5_000);
        assert!(!timer.on_time_changed(false, 21_000));
        assert_eq!(timer.played_ms(), 6_000);
        timer.update(true);
        assert!(!timer.is_waiting());
        assert_eq!(timer.played_ms(), 0);
    }

    fn state_with(second: Episode) -> State {
        let mut state = State::default();
        state.set_flags(vec![Flag {
            flag: "line".to_owned(),
            episodes: vec![episode("a"), second, episode("c")],
            position: 0,
            ..Flag::default()
        }]);
        state.set_sources(vec![Vod::default()]);
        state
    }

    #[test]
    fn next_episode_skips_selected_and_resolved_entries() {
        let state = state_with(episode("b"));
        assert_eq!(next_episode(&state, false).unwrap().url, "b");
        assert_eq!(next_episode(&state, true).unwrap().url, "a");
        let mut selected = episode("b");
        selected.selected = true;
        assert!(next_episode(&state_with(selected), false).is_none());
        let mut resolved = episode("source://episode?id=site&target=https%3A%2F%2Fcdn%2F1");
        resolved.selected = false;
        assert!(next_episode(&state_with(resolved), false).is_none());
        assert!(next_episode(&State::default(), false).is_none());
    }
}
