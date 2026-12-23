//! 播放内核的纯逻辑：跳过区间、线路/源回退、验证重试、画面/音频特效与 YouTube SABR 协议。
//!
//! 对应 TV `playback/vod/{VodSkipPolicy,VodFallbackPolicy,VerificationRetryPolicy}`；
//! 媒体引擎与界面状态留在 `pholix-app`。

pub mod audio_effect;
pub mod effect;
pub mod fallback;
pub mod history;
pub mod metadata;
pub mod preload;
pub mod request;
pub mod sabr;
pub mod skip;
pub mod state;

/// 插件「来源选择」地址：`source://episode?id=…&target=…`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceUrl {
    pub id: String,
    pub target: String,
}

/// 种子文件地址：`magnet://file?id=…&name=…&index=…`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TorrentUrl {
    pub id: String,
    pub name: String,
    pub index: i64,
}

impl SourceUrl {
    const PREFIX: &str = "source://episode?";

    /// 地址是否属于来源选择。
    #[must_use]
    pub fn matches(url: &str) -> bool {
        url.len() >= Self::PREFIX.len()
            && url[..Self::PREFIX.len()].eq_ignore_ascii_case(Self::PREFIX)
    }

    /// 解析 `id`/`target`；缺字段返回 `None`。
    #[must_use]
    pub fn parse(url: &str) -> Option<Self> {
        if !Self::matches(url) {
            return None;
        }
        let parsed = url::Url::parse(url).ok()?;
        let id = parsed
            .query_pairs()
            .find(|(name, _)| name == "id")
            .map(|(_, value)| value.into_owned())?;
        let target = parsed
            .query_pairs()
            .find(|(name, _)| name == "target")
            .map(|(_, value)| value.into_owned())?;
        if id.is_empty() || target.is_empty() {
            return None;
        }
        Some(Self { id, target })
    }

    /// 是否已是解析后的地址（来源选择或种子文件）。
    #[must_use]
    pub fn is_resolved(url: &str) -> bool {
        Self::matches(url) || TorrentUrl::matches(url)
    }

    /// 还原成可直接播放的地址；非来源选择原样返回。
    #[must_use]
    pub fn original(url: &str) -> String {
        if Self::matches(url) {
            return Self::parse(url).map_or_else(|| url.to_owned(), |parsed| parsed.id);
        }
        TorrentUrl::original(url)
    }

    /// 两个地址是否指向同一来源。
    #[must_use]
    pub fn same(first: &str, second: &str) -> bool {
        if Self::matches(first) && Self::matches(second) {
            return Self::parse(first)
                .zip(Self::parse(second))
                .is_some_and(|(left, right)| left.id == right.id);
        }
        TorrentUrl::same(first, second)
    }

    /// 历史里的地址能否在新来源 `id` 下继续使用。
    #[must_use]
    pub fn restore(saved: &str, id: &str) -> Option<String> {
        if Self::matches(saved) {
            return Self::parse(saved)
                .filter(|parsed| parsed.id == id)
                .map(|_| saved.to_owned());
        }
        TorrentUrl::restore(saved, id)
    }
}

impl TorrentUrl {
    const PREFIX: &str = "magnet://file?";

    /// 地址是否属于种子文件选择。
    #[must_use]
    pub fn matches(url: &str) -> bool {
        url.len() >= Self::PREFIX.len()
            && url[..Self::PREFIX.len()].eq_ignore_ascii_case(Self::PREFIX)
    }

    /// 解析 `id`/`name`/`index`；缺字段或 `index` 非法返回 `None`。
    #[must_use]
    pub fn parse(url: &str) -> Option<Self> {
        if !Self::matches(url) {
            return None;
        }
        let parsed = url::Url::parse(url).ok()?;
        let get = |key: &str| {
            parsed
                .query_pairs()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.into_owned())
        };
        let id = get("id")?;
        let name = get("name")?;
        let index = get("index")?.parse::<i64>().ok()?;
        if id.is_empty() || name.is_empty() || index < 0 {
            return None;
        }
        Some(Self { id, name, index })
    }

    /// 还原成磁力/HTTP 地址；非种子选择原样返回。
    #[must_use]
    pub fn original(url: &str) -> String {
        Self::parse(url).map_or_else(|| url.to_owned(), |parsed| parsed.id)
    }

    /// 两个种子地址是否指向同一个文件。
    #[must_use]
    pub fn same(first: &str, second: &str) -> bool {
        if !Self::matches(first) || !Self::matches(second) {
            return false;
        }
        Self::parse(first)
            .zip(Self::parse(second))
            .is_some_and(|(left, right)| left == right)
    }

    /// 历史里的种子地址能否在新来源下继续使用。
    #[must_use]
    pub fn restore(saved: &str, id: &str) -> Option<String> {
        Self::parse(saved)
            .filter(|parsed| parsed.id == id)
            .map(|_| saved.to_owned())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn source_url_round_trips_encoded_fields() {
        let url = "source://episode?id=site&target=https%3A%2F%2Fcdn%2F1.m3u8";
        let parsed = SourceUrl::parse(url).unwrap();
        assert_eq!(parsed.id, "site");
        assert_eq!(parsed.target, "https://cdn/1.m3u8");
        assert!(SourceUrl::is_resolved(url));
        assert_eq!(SourceUrl::original(url), "site");
        assert_eq!(SourceUrl::restore(url, "site").as_deref(), Some(url));
        assert_eq!(SourceUrl::restore(url, "other"), None);
        assert_eq!(SourceUrl::parse("https://cdn/1.m3u8"), None);
    }

    #[test]
    fn source_url_same_ignores_target_but_requires_the_same_id() {
        let first = "source://episode?id=a&target=https%3A%2F%2Fx%2F1";
        let second = "source://episode?id=a&target=https%3A%2F%2Fx%2F2";
        let other = "source://episode?id=b&target=https%3A%2F%2Fx%2F1";
        assert!(SourceUrl::same(first, second));
        assert!(!SourceUrl::same(first, other));
        assert!(!SourceUrl::same(first, "https://cdn/1.m3u8"));
    }

    #[test]
    fn torrent_url_parses_and_restores() {
        let url = "magnet://file?id=abc&name=Movie.mkv&index=2";
        let parsed = TorrentUrl::parse(url).unwrap();
        assert_eq!(parsed.id, "abc");
        assert_eq!(parsed.name, "Movie.mkv");
        assert_eq!(parsed.index, 2);
        assert!(SourceUrl::is_resolved(url));
        assert_eq!(SourceUrl::original(url), "abc");
        assert_eq!(SourceUrl::restore(url, "abc").as_deref(), Some(url));
        assert_eq!(SourceUrl::restore(url, "zzz"), None);
        assert!(!TorrentUrl::same(
            url,
            "magnet://file?id=abc&name=Other.mkv&index=2"
        ));
        assert!(TorrentUrl::parse("magnet:?xt=urn:btih:x").is_none());
    }
}
