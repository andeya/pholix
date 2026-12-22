//! 播放元数据（TV `VodPlaybackMedia` / `MediaItemFactory.buildMetadata`）。
//!
//! 只做纯字段推导；系统媒体会话、通知栏与锁屏由平台层提供。

use pholix_core::model::{Episode, Flag, Result, Vod};
use pholix_store::model::HistoryRecord;

/// 播放器与系统媒体会话共用的元数据。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MediaMetadata {
    /// 影片名；站点返回的 `list[0].vod_name` 优先。
    pub title: String,
    /// 剧集名；与影片名相同时清空。
    pub artist: String,
    /// 通知栏副标题；`artist` 非空且不同于标题时才有值。
    pub subtitle: String,
    /// 封面地址；站点 `artwork` 优先，其次历史海报。
    pub artwork: String,
    /// 供字幕搜索使用的剧集标签；单集不填。
    pub episode_label: String,
}

impl MediaMetadata {
    /// 从影片字段推导；`result` 为 type 4 的播放载荷。
    #[must_use]
    pub fn from_vod(
        vod: &Vod,
        flag: Option<&Flag>,
        episode: &Episode,
        result: Option<&Result>,
    ) -> Self {
        let name = vod_name(result);
        Self::build(
            name.as_deref().unwrap_or(vod.vod_name.as_str()),
            &vod.vod_pic,
            flag,
            episode,
            result,
        )
    }

    /// 从历史记录推导；列表页起播时没有详情对象。
    #[must_use]
    pub fn from_history(
        history: &HistoryRecord,
        flag: Option<&Flag>,
        episode: &Episode,
        result: Option<&Result>,
    ) -> Self {
        let name = vod_name(result);
        Self::build(
            name.as_deref()
                .unwrap_or_else(|| history.vod_name.as_deref().unwrap_or_default()),
            history.vod_pic.as_deref().unwrap_or_default(),
            flag,
            episode,
            result,
        )
    }

    fn build(
        fallback: &str,
        history_pic: &str,
        flag: Option<&Flag>,
        episode: &Episode,
        result: Option<&Result>,
    ) -> Self {
        let name = vod_name(result);
        let name = name.as_deref().unwrap_or_default();
        let title = if fallback.is_empty() {
            name.to_owned()
        } else if name.is_empty() || is_http_url(name) {
            fallback.trim().to_owned()
        } else {
            name.to_owned()
        };
        let artist = episode.name.trim();
        let artist = if artist == title { "" } else { artist };
        let artwork = result
            .map(|result| result.artwork.trim())
            .filter(|artwork| !artwork.is_empty())
            .unwrap_or(history_pic);
        let subtitle = if title.is_empty() || artist.is_empty() {
            String::new()
        } else {
            artist.to_owned()
        };
        Self {
            title,
            artist: artist.to_owned(),
            subtitle,
            artwork: artwork.trim().to_owned(),
            episode_label: if flag.is_some_and(|flag| flag.episodes.len() >= 2)
                && !artist.is_empty()
            {
                artist.to_owned()
            } else {
                String::new()
            },
        }
    }

    /// 通知栏/标题栏显示名：标题、副标题依次回退。
    #[must_use]
    pub fn display_title(&self) -> &str {
        if !self.title.is_empty() {
            &self.title
        } else if !self.artist.is_empty() {
            &self.artist
        } else {
            ""
        }
    }

    /// 是否有可用封面。
    #[must_use]
    pub fn has_artwork(&self) -> bool {
        !self.artwork.is_empty()
    }
}

fn vod_name(result: Option<&Result>) -> Option<String> {
    result
        .and_then(|result| result.list.first())
        .map(|vod| vod.vod_name.trim())
        .filter(|name| !name.is_empty() && !is_http_url(name))
        .map(str::to_owned)
}

fn is_http_url(value: &str) -> bool {
    let lowered = value.to_ascii_lowercase();
    if !(lowered.starts_with("http://") || lowered.starts_with("https://")) {
        return false;
    }
    url::Url::parse(value).is_ok_and(|url| url.host().is_some())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    fn episode(name: &str) -> Episode {
        Episode {
            name: name.to_owned(),
            url: format!("https://cdn/{name}"),
            ..Episode::default()
        }
    }

    fn flag(episodes: Vec<Episode>) -> Flag {
        Flag {
            flag: "线路".to_owned(),
            episodes,
            ..Flag::default()
        }
    }

    #[test]
    fn film_title_episode_artist_and_artwork_are_derived() {
        let vod = Vod {
            vod_name: "影片".to_owned(),
            vod_pic: "https://img/poster.jpg".to_owned(),
            ..Vod::default()
        };
        let flag = flag(vec![episode("第1集"), episode("第2集")]);
        let metadata = MediaMetadata::from_vod(&vod, Some(&flag), &flag.episodes[0], None);
        assert_eq!(metadata.title, "影片");
        assert_eq!(metadata.artist, "第1集");
        assert_eq!(metadata.subtitle, "第1集");
        assert_eq!(metadata.artwork, "https://img/poster.jpg");
        assert_eq!(metadata.episode_label, "第1集");
        assert_eq!(metadata.display_title(), "影片");
        assert!(metadata.has_artwork());
    }

    #[test]
    fn result_vod_name_overrides_history_and_url_names_fall_back() {
        let history = HistoryRecord {
            vod_name: Some("历史名".to_owned()),
            vod_pic: Some("https://img/history.jpg".to_owned()),
            ..HistoryRecord::default()
        };
        let one = flag(vec![episode("正片")]);
        let result = Result {
            list: vec![Vod {
                vod_name: "https://site/api?id=1".to_owned(),
                ..Vod::default()
            }],
            artwork: "https://img/result.jpg".to_owned(),
            ..Result::default()
        };
        let metadata =
            MediaMetadata::from_history(&history, Some(&one), &one.episodes[0], Some(&result));
        assert_eq!(metadata.title, "历史名");
        assert_eq!(metadata.artwork, "https://img/result.jpg");
        assert_eq!(metadata.episode_label, "", "单集不写剧集标签");
        assert_eq!(metadata.subtitle, "正片", "单集名与标题不同仍写副标题");
    }

    #[test]
    fn same_episode_name_is_not_repeated() {
        let vod = Vod {
            vod_name: "电影".to_owned(),
            ..Vod::default()
        };
        let one = flag(vec![episode("电影")]);
        let metadata = MediaMetadata::from_vod(&vod, Some(&one), &one.episodes[0], None);
        assert_eq!(metadata.artist, "");
        assert_eq!(metadata.subtitle, "");
        assert!(!metadata.has_artwork());
    }
}
