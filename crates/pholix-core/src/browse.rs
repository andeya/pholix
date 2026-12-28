//! 媒体 id、分页与环绕导航；不依赖 Media3。
//!
//! id 用固定分隔符拼接；剧集 id 从右侧找两个 `|`，与
//! `lastIndexOf` 一致（因此 flag 名不能含 `|`）。历史 key 按约定三段拆分。

/// 历史 key 的分隔符。
pub const HISTORY_SEPARATOR: &str = "@@@";
/// 字段分隔符。
pub const KEY_SEPARATOR: char = '|';

/// 详情文件夹 id。
pub const DETAIL: &str = "VD:";
/// 剧集播放 id。
pub const EPISODE: &str = "VE:";
/// 自动续播 id。
pub const PLAY: &str = "VP:";
/// 搜索结果 id。
pub const SEARCH: &str = "VS:";
/// 直播分组 id。
pub const LIVE_GROUP: &str = "LG:";
/// 直播频道 id。
pub const LIVE_CHANNEL: &str = "LC:";

/// 历史 key：`siteKey@@@vodId@@@cid`。
#[must_use]
pub fn history_key(site_key: &str, vod_id: &str, cid: i32) -> String {
    format!("{site_key}{HISTORY_SEPARATOR}{vod_id}{HISTORY_SEPARATOR}{cid}")
}

/// 作品键：`titleKey@@@year@@@0`；同一部作品跨来源共用一个历史/收藏键。
///
/// 片名先按 [`crate::work::title_key`] 归一化并去掉历史分隔符 `@`，年份缺失记 0。
#[must_use]
pub fn work_key(vod: &crate::model::Vod) -> String {
    let title: String = crate::work::title_key(&vod.vod_name)
        .chars()
        .filter(|ch| *ch != '@')
        .collect();
    let year = crate::work::year(vod).unwrap_or(0);
    format!("{title}{HISTORY_SEPARATOR}{year}{HISTORY_SEPARATOR}0")
}

/// 回读 `history_key`；cid 不是整数或段数不足返回 `None`。
#[must_use]
pub fn parse_history_key(key: &str) -> Option<(&str, &str, i32)> {
    let mut parts = key.splitn(3, HISTORY_SEPARATOR);
    let site_key = parts.next()?;
    let vod_id = parts.next()?;
    let cid = parts.next()?.parse().ok()?;
    if site_key.is_empty() || vod_id.is_empty() {
        return None;
    }
    Some((site_key, vod_id, cid))
}

/// 剧集导航 key：`historyKey|flagName|index`。
#[must_use]
pub fn episode_key(history_key: &str, flag: &str, index: usize) -> String {
    format!("{history_key}{KEY_SEPARATOR}{flag}{KEY_SEPARATOR}{index}")
}

/// 解析 `VE:` id；从右侧取 index 与 flag，剩余部分整体作为 history key。
#[must_use]
pub fn parse_episode_id(media_id: &str) -> Option<(&str, &str, usize)> {
    let body = media_id.strip_prefix(EPISODE)?;
    let (rest, index) = body.rsplit_once(KEY_SEPARATOR)?;
    let (history_key, flag) = rest.rsplit_once(KEY_SEPARATOR)?;
    if history_key.is_empty() || flag.is_empty() {
        return None;
    }
    Some((history_key, flag, index.parse().ok()?))
}

/// `VE:` + [`episode_key`]。
#[must_use]
pub fn episode_id(history_key: &str, flag: &str, index: usize) -> String {
    format!("{EPISODE}{}", episode_key(history_key, flag, index))
}

/// 搜索 id：`VS:siteKey|vodId`。
#[must_use]
pub fn search_id(site_key: &str, vod_id: &str) -> String {
    format!("{SEARCH}{site_key}{KEY_SEPARATOR}{vod_id}")
}

/// 解析搜索 id；站点 key 或剧集 id 为空返回 `None`。
#[must_use]
pub fn parse_search_id(media_id: &str) -> Option<(&str, &str)> {
    let body = media_id.strip_prefix(SEARCH)?;
    let (site_key, vod_id) = body.split_once(KEY_SEPARATOR)?;
    if site_key.is_empty() || vod_id.is_empty() {
        return None;
    }
    Some((site_key, vod_id))
}

/// 直播频道 id：`LC:groupName|index`。
#[must_use]
pub fn live_channel_id(group: &str, index: usize) -> String {
    format!("{LIVE_CHANNEL}{group}{KEY_SEPARATOR}{index}")
}

/// 解析直播频道 id；分组名从右侧 index 之前整体保留。
#[must_use]
pub fn parse_live_channel_id(media_id: &str) -> Option<(&str, usize)> {
    let body = media_id.strip_prefix(LIVE_CHANNEL)?;
    let (group, index) = body.rsplit_once(KEY_SEPARATOR)?;
    if group.is_empty() {
        return None;
    }
    Some((group, index.parse().ok()?))
}

/// 直播分组 id：`LG:groupName`。
#[must_use]
pub fn live_group_id(group: &str) -> String {
    format!("{LIVE_GROUP}{group}")
}

/// 解析直播分组 id；空分组名返回 `None`。
#[must_use]
pub fn parse_live_group_id(media_id: &str) -> Option<&str> {
    media_id
        .strip_prefix(LIVE_GROUP)
        .filter(|group| !group.is_empty())
}

/// `historyKey|flag`。
#[must_use]
pub fn episode_count_key(history_key: &str, flag: &str) -> String {
    format!("{history_key}{KEY_SEPARATOR}{flag}")
}

/// `((current + delta) % count + count) % count`。
#[must_use]
pub fn wrap_index(current: usize, delta: i64, count: usize) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let count = i64::try_from(count).ok()?;
    let current = i64::try_from(current).ok()?;
    Some((((current + delta) % count + count) % count) as usize)
}

/// 可见区间；`page_size <= 0` 表示不分页。
#[must_use]
pub fn page_bounds(len: usize, page: usize, page_size: usize) -> std::ops::Range<usize> {
    if page_size == 0 {
        return 0..len;
    }
    let from = page.saturating_mul(page_size).min(len);
    from..(from + page_size).min(len)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn history_key_round_trips_with_symbols_in_parts() {
        let key = history_key("a|b", "vod", 7);
        assert_eq!(key, "a|b@@@vod@@@7");
        assert_eq!(parse_history_key(&key), Some(("a|b", "vod", 7)));
        let key = history_key("site", "vod", 7);
        assert_eq!(parse_history_key(&key), Some(("site", "vod", 7)));
        assert_eq!(parse_history_key("site@@@vod"), None);
        assert_eq!(parse_history_key("site@@@vod@@@x"), None);
    }

    #[test]
    fn work_key_is_shared_across_sources_and_split_by_year() {
        let mut a = crate::model::Vod {
            vod_id: "1".to_owned(),
            vod_name: " 测试·电影 ".to_owned(),
            vod_year: "2024".to_owned(),
            ..crate::model::Vod::default()
        };
        let b = crate::model::Vod {
            vod_id: "2".to_owned(),
            vod_name: "测试电影".to_owned(),
            vod_year: "2024".to_owned(),
            ..crate::model::Vod::default()
        };
        assert_eq!(work_key(&a), work_key(&b), "不同来源的同一部作品共用键");
        assert_eq!(work_key(&a), "测试电影@@@2024@@@0");
        a.vod_year = "2020".to_owned();
        assert_ne!(work_key(&a), work_key(&b), "不同年份分开");
        a.vod_year.clear();
        assert_eq!(work_key(&a), "测试电影@@@0@@@0", "缺年份记 0");
        a.vod_name = "a@b".to_owned();
        assert_eq!(work_key(&a), "ab@@@0@@@0", "键里不残留分隔符");
    }

    #[test]
    fn episode_id_uses_last_two_separators() {
        let history = history_key("site", "vod", 3);
        let id = episode_id(&history, "flag", 12);
        assert_eq!(parse_episode_id(&id), Some((history.as_str(), "flag", 12)));
        // 从右侧取分隔符：flag 含 `|` 时会被截断，这里实现该行为而不是修正它。
        let piped = format!("{EPISODE}{history}|flag|x|12");
        assert_eq!(
            parse_episode_id(&piped).map(|(h, f, i)| (h.to_owned(), f.to_owned(), i)),
            Some((format!("{history}|flag"), "x".to_owned(), 12))
        );
        assert_eq!(parse_episode_id("VE:no-separators"), None);
        assert_eq!(parse_episode_id("VE:a|b|not-a-number"), None);
        assert_eq!(parse_episode_id("VP:a|b|1"), None);
    }

    #[test]
    fn search_id_round_trips_first_separator_only() {
        let id = search_id("site", "vod|id");
        assert_eq!(id, "VS:site|vod|id");
        assert_eq!(parse_search_id(&id), Some(("site", "vod|id")));
        assert_eq!(parse_search_id("VS:site"), None);
        assert_eq!(parse_search_id("VD:site|vod"), None);
    }

    #[test]
    fn live_ids_split_on_the_right() {
        let id = live_channel_id("央视|高清", 7);
        assert_eq!(id, "LC:央视|高清|7");
        assert_eq!(parse_live_channel_id(&id), Some(("央视|高清", 7)));
        assert_eq!(parse_live_channel_id("LC:|1"), None);
        assert_eq!(parse_live_channel_id("LC:group|x"), None);
        assert_eq!(parse_live_group_id("LG:央视"), Some("央视"));
        assert_eq!(parse_live_group_id("LG:"), None);
        assert_eq!(parse_live_group_id("LC:央视"), None);
        assert_eq!(live_group_id("央视"), "LG:央视");
    }

    #[test]
    fn wrap_index_matches_java_for_negative_and_overflowing_deltas() {
        assert_eq!(wrap_index(0, -1, 5), Some(4));
        assert_eq!(wrap_index(4, 1, 5), Some(0));
        assert_eq!(wrap_index(2, 13, 5), Some(0));
        assert_eq!(wrap_index(2, -13, 5), Some(4));
        assert_eq!(wrap_index(0, 0, 0), None);
    }

    #[test]
    fn page_bounds_clamp_to_len() {
        assert_eq!(page_bounds(10, 0, 3), 0..3);
        assert_eq!(page_bounds(10, 3, 3), 9..10);
        assert_eq!(page_bounds(10, 4, 3), 10..10);
        assert_eq!(page_bounds(10, usize::MAX, 3), 10..10);
        assert_eq!(page_bounds(4, 0, 0), 0..4);
    }
}
