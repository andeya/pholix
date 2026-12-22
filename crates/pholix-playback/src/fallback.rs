//! 线路/源回退与验证重试策略。
//!
//! 对应 TV `playback/vod/VodFallbackPolicy` 与 `VerificationRetryPolicy` 中不依赖
//! 网络、数据库和宿主 UI 的决策部分。搜索请求、源切换动画和播放器调用由调用方执行。

use std::collections::BTreeSet;

use pholix_core::model::{Flag, Vod};

/// 线路与搜索源的回退状态。
#[derive(Debug, Clone, Default)]
pub struct FallbackState {
    flags: Vec<Flag>,
    sources: Vec<Vod>,
    failed_ids: BTreeSet<String>,
    keyword: String,
    auto_fallback: bool,
    select_first_source: bool,
}

impl FallbackState {
    /// 设置详情返回的线路，默认不选中任何线路。
    pub fn set_flags(&mut self, flags: Vec<Flag>) {
        self.flags = flags;
    }

    #[must_use]
    pub fn flags(&self) -> &[Flag] {
        &self.flags
    }

    #[must_use]
    pub fn has_flags(&self) -> bool {
        !self.flags.is_empty()
    }

    #[must_use]
    pub fn sources(&self) -> &[Vod] {
        &self.sources
    }

    #[must_use]
    pub fn has_sources(&self) -> bool {
        !self.sources.is_empty()
    }

    /// 当前选中线路下标；没有选中时回退到 0，与 TV `getFlagPosition` 一致。
    #[must_use]
    pub fn flag_position(&self) -> usize {
        self.flags
            .iter()
            .position(|flag| flag.selected)
            .unwrap_or(0)
    }

    #[must_use]
    pub fn current_flag(&self) -> Option<&Flag> {
        self.flags.get(self.flag_position())
    }

    /// TV `bindFlag`：按线路名互斥选中。
    pub fn select_flag(&mut self, name: &str) -> bool {
        let Some(index) = self.flags.iter().position(|flag| flag.flag == name) else {
            return false;
        };
        for (current, flag) in self.flags.iter_mut().enumerate() {
            flag.selected = current == index;
        }
        true
    }

    /// 是否有可播放剧集。
    #[must_use]
    pub fn has_episode(&self) -> bool {
        self.current_flag()
            .is_some_and(|flag| !flag.episodes.is_empty())
    }

    /// 下一条可用线路；从当前线路之后开始，选中并返回它。
    ///
    /// 对应 TV `fallbackToNextLine`。TV 只跳过缺 NewPipe 的空线路；
    /// 这里同时跳过所有空剧集线路，避免宿主把空线路当成可播放结果。
    pub fn next_line(&mut self) -> Option<Flag> {
        let start = self.flag_position() + 1;
        let index =
            (start..self.flags.len()).find(|index| !self.flags[*index].episodes.is_empty())?;
        for (current, flag) in self.flags.iter_mut().enumerate() {
            flag.selected = current == index;
        }
        self.flags.get(index).cloned()
    }

    /// 自动回退时源名必须完全一致；手动回退只要求包含关键字。
    pub fn set_search(&mut self, keyword: &str, auto_fallback: bool) {
        self.keyword = keyword.to_owned();
        self.auto_fallback = auto_fallback;
        self.select_first_source = auto_fallback;
    }

    #[must_use]
    pub fn is_auto_fallback(&self) -> bool {
        self.auto_fallback
    }

    #[must_use]
    pub fn is_select_first_source(&self) -> bool {
        self.select_first_source
    }

    #[must_use]
    pub fn has_failed_id(&self, id: &str) -> bool {
        self.failed_ids.contains(id)
    }

    /// 记录一个不可再选的片；空 id 忽略。
    pub fn mark_failed(&mut self, id: &str) {
        if !id.is_empty() {
            self.failed_ids.insert(id.to_owned());
        }
    }

    /// TV `onSearchResult`：过滤当前源、已失败源和不匹配的片名。
    pub fn set_search_items(&mut self, items: Vec<Vod>, current_id: &str) {
        self.sources = items
            .into_iter()
            .filter(|item| !self.is_mismatch(item, current_id))
            .collect();
    }

    fn is_mismatch(&self, item: &Vod, current_id: &str) -> bool {
        if !current_id.is_empty() && item.vod_id == current_id {
            return true;
        }
        if self.failed_ids.contains(&item.vod_id) {
            return true;
        }
        if self.auto_fallback {
            item.vod_name != self.keyword
        } else {
            !item.vod_name.contains(&self.keyword)
        }
    }

    /// TV `nextSource`：取走第一个源，并把当前片标记为失败。
    pub fn take_next_source(&mut self, current_id: &str) -> Option<Vod> {
        if self.sources.is_empty() {
            return None;
        }
        let item = self.sources.remove(0);
        self.select_first_source = false;
        self.mark_failed(current_id);
        Some(item)
    }

    /// TV `reset` 中与回退相关的部分。
    pub fn reset(&mut self) {
        self.flags.clear();
        self.sources.clear();
        self.failed_ids.clear();
        self.keyword.clear();
        self.auto_fallback = false;
        self.select_first_source = false;
    }
}

/// TV `VerificationRetryPolicy`：同一站点同一集只自动验证一次。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VerificationRetry {
    site: Option<String>,
    episode: Option<String>,
}

impl VerificationRetry {
    /// 首次针对该站点/剧集返回 `true`；重复调用返回 `false`。
    pub fn try_acquire(&mut self, site: &str, episode: &str) -> bool {
        if self.site.as_deref() == Some(site) && self.episode.as_deref() == Some(episode) {
            return false;
        }
        self.site = Some(site.to_owned());
        self.episode = Some(episode.to_owned());
        true
    }

    pub fn reset(&mut self) {
        self.site = None;
        self.episode = None;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use pholix_core::model::Episode;

    use super::*;

    fn flag(name: &str, episodes: usize) -> Flag {
        Flag {
            flag: name.to_owned(),
            episodes: (0..episodes)
                .map(|index| Episode {
                    name: format!("{name}-{index}"),
                    url: format!("{name}://{index}"),
                    ..Episode::default()
                })
                .collect(),
            ..Flag::default()
        }
    }

    fn vod(id: &str, name: &str) -> Vod {
        Vod {
            vod_id: id.to_owned(),
            vod_name: name.to_owned(),
            ..Vod::default()
        }
    }

    #[test]
    fn next_line_skips_empty_flags_and_selects_exclusively() {
        let mut state = FallbackState::default();
        state.set_flags(vec![flag("a", 1), flag("empty", 0), flag("b", 2)]);
        state.select_flag("a");
        assert_eq!(state.current_flag().unwrap().flag, "a");
        assert_eq!(state.next_line().unwrap().flag, "b");
        assert_eq!(state.current_flag().unwrap().flag, "b");
        assert_eq!(state.flags().iter().filter(|flag| flag.selected).count(), 1);
        assert!(state.next_line().is_none());
    }

    #[test]
    fn no_selected_flag_starts_after_index_zero_like_tv() {
        let mut state = FallbackState::default();
        state.set_flags(vec![flag("a", 1), flag("b", 1)]);
        assert_eq!(state.flag_position(), 0);
        assert_eq!(state.next_line().unwrap().flag, "b");
    }

    #[test]
    fn search_filters_current_failed_and_mismatched_names() {
        let mut state = FallbackState::default();
        state.set_search("剧名", true);
        state.mark_failed("failed");
        // 当前源由 current_id 过滤，已失败源由 failed_ids 过滤，片名必须完全一致。
        state.set_search_items(
            vec![
                vod("current", "剧名"),
                vod("failed", "剧名"),
                vod("other", "剧名2"),
                vod("ok", "剧名"),
            ],
            "current",
        );
        assert_eq!(state.sources()[0].vod_id, "ok");

        let mut manual = FallbackState::default();
        manual.set_search("剧", false);
        manual.set_search_items(
            vec![vod("1", "剧名"), vod("2", "别的剧"), vod("3", "无关")],
            "",
        );
        assert_eq!(manual.sources().len(), 2);
    }

    #[test]
    fn take_next_source_marks_failed_and_disables_auto_first() {
        let mut state = FallbackState::default();
        state.set_search("keyword", true);
        state.set_search_items(
            vec![vod("next", "keyword"), vod("later", "keyword")],
            "current",
        );
        let item = state.take_next_source("current").unwrap();
        assert_eq!(item.vod_id, "next");
        assert!(state.has_failed_id("current"));
        assert!(!state.is_select_first_source());
        assert_eq!(state.sources().len(), 1);
        assert!(state.take_next_source("next").is_some());
        assert!(state.take_next_source("later").is_none());
        assert!(state.has_failed_id("next"));
    }

    #[test]
    fn verification_retry_is_scoped_to_site_and_episode() {
        let mut retry = VerificationRetry::default();
        assert!(retry.try_acquire("site", "ep"));
        assert!(!retry.try_acquire("site", "ep"));
        assert!(retry.try_acquire("site", "ep2"));
        assert!(retry.try_acquire("site2", "ep2"));
        retry.reset();
        assert!(retry.try_acquire("site", "ep"));
    }

    #[test]
    fn reset_clears_every_fallback_field() {
        let mut state = FallbackState::default();
        state.set_flags(vec![flag("a", 1)]);
        state.set_search("k", true);
        state.set_search_items(vec![vod("a", "k")], "");
        state.reset();
        assert!(!state.has_flags());
        assert!(!state.has_sources());
        assert!(!state.is_auto_fallback());
        assert!(!state.has_failed_id("a"));
    }
}
