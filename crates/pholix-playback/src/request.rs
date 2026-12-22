//! 一次点播请求（TV `VodPlayRequest`）。
//!
//! 只保留平台无关字段；YouTube 画质选择作为请求身份的一部分。

use pholix_core::model::{Episode, Flag, Result};

use crate::skip::TIME_UNSET;

/// YouTube 直链画质；`video_id` 与站点返回的 SABR 源不一致时回退。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YouTubeQuality {
    pub video_id: String,
    pub position: i32,
}

/// 线路 + 剧集 + 起播位置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub key: String,
    pub flag: String,
    pub id: String,
    pub builtin: bool,
    pub quality_position: i32,
    pub start_position_ms: i64,
    pub replay: bool,
    pub youtube: Option<YouTubeQuality>,
}

impl Request {
    /// 新请求；`start_position_ms` 用 `TIME_UNSET` 表示接着历史。
    #[must_use]
    pub fn new(
        key: &str,
        flag: &Flag,
        episode: &Episode,
        builtin: bool,
        quality_position: i32,
        start_position_ms: i64,
    ) -> Self {
        Self {
            key: key.to_owned(),
            flag: flag.flag.clone(),
            id: episode.url.clone(),
            builtin,
            quality_position,
            start_position_ms,
            replay: false,
            youtube: None,
        }
    }

    /// 换一集，其余字段不变。
    #[must_use]
    pub fn with_episode(&self, episode: &Episode) -> Self {
        Self {
            id: episode.url.clone(),
            ..self.clone()
        }
    }

    /// 带 YouTube 画质选择。
    #[must_use]
    pub fn with_youtube_quality(&self, quality: YouTubeQuality) -> Self {
        Self {
            youtube: Some(quality),
            ..self.clone()
        }
    }

    /// 站点返回的 SABR 源对应的画质位置；视频不匹配时回退 SABR。
    #[must_use]
    pub fn youtube_quality_position(&self, video_id: &str) -> i32 {
        self.youtube
            .as_ref()
            .filter(|quality| quality.video_id == video_id)
            .map_or(1, |quality| quality.position)
    }

    /// 回放：丢掉起播位置并标记 `replay`。
    #[must_use]
    pub fn as_replay(&self) -> Self {
        Self {
            start_position_ms: TIME_UNSET,
            replay: true,
            ..self.clone()
        }
    }

    /// 是否与 `key`/线路/剧集一致。
    #[must_use]
    pub fn matches(&self, key: &str, flag: &Flag, episode: &Episode) -> bool {
        self.key == key && self.flag == flag.flag && self.id == episode.url
    }

    /// 两个请求是否等价（含内置/画质/回放）。
    #[must_use]
    pub fn matches_request(&self, other: &Self) -> bool {
        self.builtin == other.builtin
            && self.quality_position == other.quality_position
            && self.key == other.key
            && self.flag == other.flag
            && self.id == other.id
            && self.replay == other.replay
            && self.youtube == other.youtube
    }

    /// 站点返回的线路是否可用于本请求：空线路视为兼容。
    #[must_use]
    pub fn accepts(&self, result: &Result) -> bool {
        result.flag.is_empty() || self.flag == result.flag
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    fn flag(name: &str, url: &str) -> Flag {
        Flag {
            flag: name.to_owned(),
            episodes: vec![Episode {
                url: url.to_owned(),
                ..Episode::default()
            }],
            ..Flag::default()
        }
    }

    #[test]
    fn request_round_trips_episode_and_replay() {
        let line = flag("line", "https://cdn/1");
        let request = Request::new("site", &line, &line.episodes[0], true, 2, 30_000);
        assert_eq!(request.flag, "line");
        assert_eq!(request.id, "https://cdn/1");
        assert!(request.matches("site", &line, &line.episodes[0]));
        assert!(!request.matches("other", &line, &line.episodes[0]));
        let next = Episode {
            url: "https://cdn/2".to_owned(),
            ..Episode::default()
        };
        let moved = request.with_episode(&next);
        assert_eq!(moved.id, "https://cdn/2");
        assert_eq!(moved.start_position_ms, 30_000);
        let replay = request.as_replay();
        assert!(replay.replay);
        assert_eq!(replay.start_position_ms, TIME_UNSET);
        assert!(!request.matches_request(&replay));
        assert!(request.matches_request(&request.clone()));
    }

    #[test]
    fn youtube_quality_is_part_of_request_identity() {
        let line = flag("line", "https://youtu.be/1");
        let request = Request::new("site", &line, &line.episodes[0], false, 0, TIME_UNSET);
        let selected = request.with_youtube_quality(YouTubeQuality {
            video_id: "1".to_owned(),
            position: 3,
        });
        assert_eq!(selected.youtube_quality_position("1"), 3);
        assert_eq!(
            selected.youtube_quality_position("2"),
            1,
            "视频不匹配回退 SABR"
        );
        assert!(!request.matches_request(&selected));
        let replay = selected.as_replay();
        assert_eq!(replay.youtube, selected.youtube, "回放保留画质");
        assert_eq!(
            selected.with_episode(&Episode::default()).youtube,
            selected.youtube
        );
    }

    #[test]
    fn accepts_empty_flag_or_the_same_line() {
        let line = flag("line", "u");
        let request = Request::new("site", &line, &line.episodes[0], false, 0, TIME_UNSET);
        assert!(request.accepts(&Result::default()));
        assert!(request.accepts(&Result {
            flag: "line".to_owned(),
            ..Result::default()
        }));
        assert!(!request.accepts(&Result {
            flag: "other".to_owned(),
            ..Result::default()
        }));
    }
}
