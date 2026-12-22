//! 点播播放状态（TV `VodPlaybackState` 的平台无关子集）。
//!
//! 媒体句柄、`MediaMetadata` 与 YouTube 画质留在 app；这里只维护线路/剧集、
//! 当前请求、失败集合与预取条目。

use std::collections::BTreeSet;

use pholix_core::model::{Episode, Flag, Result, Vod};
use pholix_store::model::HistoryRecord;

use crate::request::Request;
use crate::skip::TIME_UNSET;

/// 已完成或进行中的预取。
#[derive(Debug, Clone, PartialEq)]
pub struct PreloadEntry {
    pub request: Request,
    pub result: Option<Result>,
    pub start_position_ms: i64,
}

impl PreloadEntry {
    /// 请求已发出、结果未回。
    #[must_use]
    pub fn is_pending(&self) -> bool {
        self.result.is_none()
    }

    /// 是否预取了媒体起播位置。
    #[must_use]
    pub fn has_media_preload(&self) -> bool {
        self.start_position_ms != TIME_UNSET
    }
}

/// 点播播放状态。
#[derive(Debug, Clone, Default)]
pub struct State {
    failed_ids: BTreeSet<String>,
    sources: Vec<Vod>,
    flags: Vec<Flag>,
    pending_request: Option<Request>,
    playing_request: Option<Request>,
    preload: Option<PreloadEntry>,
    quality: Result,
    history: Option<HistoryRecord>,
    detail_key: String,
    detail_id: String,
    search_keyword: String,
    quality_position: i32,
    select_first_source: bool,
    auto_fallback: bool,
    use_parse: bool,
    builtin: bool,
}

impl State {
    /// 清空全部状态。
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn add_failed_id(&mut self, id: &str) {
        if !id.is_empty() {
            self.failed_ids.insert(id.to_owned());
        }
    }

    #[must_use]
    pub fn has_failed_id(&self, id: &str) -> bool {
        self.failed_ids.contains(id)
    }

    #[must_use]
    pub fn sources(&self) -> &[Vod] {
        &self.sources
    }

    pub fn set_sources(&mut self, items: Vec<Vod>) {
        self.sources = items;
    }

    /// 取走第一条线路。
    pub fn remove_first_source(&mut self) -> Option<Vod> {
        if self.sources.is_empty() {
            None
        } else {
            Some(self.sources.remove(0))
        }
    }

    #[must_use]
    pub fn has_sources(&self) -> bool {
        !self.sources.is_empty()
    }

    #[must_use]
    pub fn flags(&self) -> &[Flag] {
        &self.flags
    }

    pub fn set_flags(&mut self, items: Vec<Flag>) {
        self.flags = items;
    }

    #[must_use]
    pub fn has_flags(&self) -> bool {
        !self.flags.is_empty()
    }

    /// 选中线路位置；无选中时 0。
    #[must_use]
    pub fn flag_position(&self) -> usize {
        self.flags
            .iter()
            .position(|flag| flag.selected)
            .unwrap_or(0)
    }

    #[must_use]
    pub fn flag(&self) -> Option<&Flag> {
        self.flags.get(self.flag_position())
    }

    /// 当前集；位置越界或线路为空时取第一集。
    #[must_use]
    pub fn episode(&self) -> Option<&Episode> {
        let flag = self.flag()?;
        let position = usize::try_from(flag.position).unwrap_or(usize::MAX);
        flag.episodes
            .get(position)
            .or_else(|| flag.episodes.first())
    }

    #[must_use]
    pub fn has_episode(&self) -> bool {
        self.flag().is_some_and(|flag| !flag.episodes.is_empty())
    }

    /// 相对当前集偏移；越界夹到首/末集。
    #[must_use]
    pub fn relative_episode(&self, offset: i32) -> Option<&Episode> {
        let flag = self.flag()?;
        if flag.episodes.is_empty() {
            return None;
        }
        let last = flag.episodes.len() as i64 - 1;
        let position = (i64::from(flag.position) + i64::from(offset)).clamp(0, last);
        flag.episodes.get(usize::try_from(position).ok()?)
    }

    /// 按请求匹配线路/剧集；遍历所有线路。
    #[must_use]
    pub fn find_episode(&self, key: &str, request: &Request) -> Option<&Episode> {
        self.flags
            .iter()
            .find_map(|flag| self.find_episode_in(key, flag, request))
    }

    /// 在指定线路里按请求匹配剧集。
    #[must_use]
    pub fn find_episode_in<'a>(
        &self,
        key: &str,
        flag: &'a Flag,
        request: &Request,
    ) -> Option<&'a Episode> {
        flag.episodes
            .iter()
            .find(|episode| request.matches(key, flag, episode))
    }

    /// 请求所属线路。
    #[must_use]
    pub fn find_flag(&self, key: &str, request: &Request) -> Option<&Flag> {
        self.flags
            .iter()
            .find(|flag| self.find_episode_in(key, flag, request).is_some())
    }

    #[must_use]
    pub fn quality(&self) -> &Result {
        &self.quality
    }

    pub fn set_quality(&mut self, quality: Result) {
        self.quality = quality;
    }

    #[must_use]
    pub fn quality_position(&self) -> i32 {
        self.quality_position
    }

    pub fn set_quality_position(&mut self, position: i32) {
        self.quality_position = position;
    }

    /// 以当前内置/画质设置构造请求。
    #[must_use]
    pub fn create_request(
        &self,
        key: &str,
        flag: &Flag,
        episode: &Episode,
        start_position_ms: i64,
    ) -> Request {
        Request::new(
            key,
            flag,
            episode,
            self.builtin,
            self.quality_position,
            start_position_ms,
        )
    }

    #[must_use]
    pub fn history(&self) -> Option<&HistoryRecord> {
        self.history.as_ref()
    }

    pub fn set_history(&mut self, history: HistoryRecord) {
        self.history = Some(history);
    }

    #[must_use]
    pub fn is_detail_requested(&self, key: &str, id: &str) -> bool {
        self.detail_key == key && self.detail_id == id
    }

    pub fn set_detail_request(&mut self, key: &str, id: &str) {
        self.detail_key.clear();
        self.detail_key.push_str(key);
        self.detail_id.clear();
        self.detail_id.push_str(id);
    }

    pub fn set_pending_request(&mut self, request: Request) {
        self.quality_position = request.quality_position;
        self.pending_request = Some(request);
        self.playing_request = None;
    }

    pub fn set_playing_request(&mut self, request: Request) {
        self.quality_position = request.quality_position;
        self.playing_request = Some(request);
        self.pending_request = None;
    }

    #[must_use]
    pub fn pending_request(&self) -> Option<&Request> {
        self.pending_request.as_ref()
    }

    #[must_use]
    pub fn playing_request(&self) -> Option<&Request> {
        self.playing_request.as_ref()
    }

    #[must_use]
    pub fn active_request(&self) -> Option<&Request> {
        self.pending_request
            .as_ref()
            .or(self.playing_request.as_ref())
    }

    pub fn clear_play_request(&mut self) {
        self.pending_request = None;
        self.playing_request = None;
    }

    #[must_use]
    pub fn preload(&self) -> Option<&PreloadEntry> {
        self.preload.as_ref()
    }

    pub fn begin_preload(&mut self, request: Request) {
        self.preload = Some(PreloadEntry {
            request,
            result: None,
            start_position_ms: TIME_UNSET,
        });
    }

    pub fn complete_preload(&mut self, result: Result, start_position_ms: i64) {
        if let Some(preload) = self.preload.as_mut() {
            preload.result = Some(result);
            preload.start_position_ms = start_position_ms;
        }
    }

    /// 取走与当前线路/剧集匹配的已完成预取；不匹配返回 `None`。
    pub fn consume_preload(
        &mut self,
        key: &str,
        flag: &Flag,
        episode: &Episode,
    ) -> Option<PreloadEntry> {
        let preload = self.preload.as_ref()?;
        if preload.is_pending() || !preload.request.matches(key, flag, episode) {
            return None;
        }
        self.preload.take()
    }

    pub fn clear_preload(&mut self) {
        self.preload = None;
    }

    #[must_use]
    pub fn is_select_first_source(&self) -> bool {
        self.select_first_source
    }

    pub fn set_select_first_source(&mut self, value: bool) {
        self.select_first_source = value;
    }

    #[must_use]
    pub fn is_auto_fallback(&self) -> bool {
        self.auto_fallback
    }

    pub fn set_auto_fallback(&mut self, value: bool) {
        self.auto_fallback = value;
    }

    #[must_use]
    pub fn is_use_parse(&self) -> bool {
        self.use_parse
    }

    pub fn set_use_parse(&mut self, value: bool) {
        self.use_parse = value;
    }

    #[must_use]
    pub fn is_builtin(&self) -> bool {
        self.builtin
    }

    pub fn set_builtin(&mut self, value: bool) {
        self.builtin = value;
    }

    #[must_use]
    pub fn search_keyword(&self) -> &str {
        &self.search_keyword
    }

    pub fn set_search_keyword(&mut self, keyword: Option<&str>) {
        self.search_keyword.clear();
        self.search_keyword.push_str(keyword.unwrap_or_default());
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;
    use crate::skip::AUTO_SKIP;

    fn episode(url: &str) -> Episode {
        Episode {
            url: url.to_owned(),
            ..Episode::default()
        }
    }

    fn flag(name: &str, position: i32) -> Flag {
        Flag {
            flag: name.to_owned(),
            position,
            episodes: vec![episode("a"), episode("b"), episode("c")],
            ..Flag::default()
        }
    }

    fn vod(id: &str) -> Vod {
        Vod {
            vod_id: id.to_owned(),
            vod_name: id.to_owned(),
            ..Vod::default()
        }
    }

    #[test]
    fn episode_selection_survives_out_of_range_positions() {
        let mut state = State::default();
        state.set_flags(vec![flag("line", 1), flag("other", 9)]);
        assert_eq!(state.flag().unwrap().flag, "line");
        assert_eq!(state.flag_position(), 0);
        assert_eq!(state.episode().unwrap().url, "b");
        assert_eq!(state.relative_episode(-5).unwrap().url, "a");
        assert_eq!(state.relative_episode(5).unwrap().url, "c");
        state.flags[1].selected = true;
        assert_eq!(state.flag_position(), 1);
        assert_eq!(state.episode().unwrap().url, "a");
        state.set_flags(Vec::new());
        assert!(!state.has_episode());
        assert!(state.episode().is_none());
    }

    #[test]
    fn sources_reports_and_removes_in_order() {
        let mut state = State::default();
        assert!(!state.has_sources());
        assert!(state.remove_first_source().is_none());
        state.set_sources(vec![vod("a"), vod("b")]);
        assert!(state.has_sources());
        assert_eq!(state.remove_first_source().unwrap().vod_id, "a");
        assert_eq!(state.sources()[0].vod_id, "b");
        assert!(!state.has_failed_id(""));
        state.add_failed_id("b");
        state.add_failed_id("");
        assert!(state.has_failed_id("b"));
        assert!(!state.has_failed_id(""));
    }

    #[test]
    fn requests_move_between_pending_and_playing() {
        let line = flag("line", 0);
        let mut state = State::default();
        state.set_quality_position(2);
        state.set_builtin(true);
        let request = state.create_request("site", &line, &line.episodes[1], AUTO_SKIP);
        assert!(request.builtin);
        assert_eq!(request.quality_position, 2);
        state.set_pending_request(request.clone());
        assert_eq!(state.active_request(), Some(&request));
        assert_eq!(state.quality_position(), 2);
        let next = request.with_episode(&line.episodes[2]);
        state.set_playing_request(next);
        assert!(state.pending_request().is_none());
        assert_eq!(state.active_request(), state.playing_request());
        state.clear_play_request();
        assert!(state.active_request().is_none());
    }

    #[test]
    fn find_episode_and_flag_follow_the_request() {
        let mut state = State::default();
        let line = flag("line", 0);
        state.set_flags(vec![flag("other", 0), line.clone()]);
        let request = Request::new("site", &line, &line.episodes[2], false, 0, TIME_UNSET);
        assert_eq!(state.find_episode("site", &request).unwrap().url, "c");
        assert_eq!(state.find_flag("site", &request).unwrap().flag, "line");
        assert!(state.find_episode("other", &request).is_none());
    }

    #[test]
    fn preload_is_consumed_only_when_complete_and_matching() {
        let line = flag("line", 0);
        let mut state = State::default();
        let request = Request::new("site", &line, &line.episodes[1], false, 0, TIME_UNSET);
        state.begin_preload(request.clone());
        assert!(state.preload().unwrap().is_pending());
        assert!(
            state
                .consume_preload("site", &line, &line.episodes[1])
                .is_none()
        );
        state.complete_preload(Result::default(), 5_000);
        assert!(state.preload().unwrap().has_media_preload());
        assert!(
            state
                .consume_preload("site", &line, &line.episodes[0])
                .is_none()
        );
        let taken = state
            .consume_preload("site", &line, &line.episodes[1])
            .unwrap();
        assert_eq!(taken.start_position_ms, 5_000);
        assert!(state.preload().is_none());
    }

    #[test]
    fn detail_and_keyword_normalize_empty_values() {
        let mut state = State::default();
        assert!(state.is_detail_requested("", ""));
        assert!(!state.is_detail_requested("site", ""));
        state.set_detail_request("site", "1");
        assert!(state.is_detail_requested("site", "1"));
        assert!(!state.is_detail_requested("site", "2"));
        state.set_search_keyword(Some(" 片名 "));
        assert_eq!(state.search_keyword(), " 片名 ");
        state.set_search_keyword(None);
        assert_eq!(state.search_keyword(), "");
        state.reset();
        assert!(!state.is_detail_requested("site", "1"));
        assert!(state.history().is_none());
    }
}
