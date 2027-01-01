//! 分类名归一：把各站点对同一类内容的叫法聚到同一个分组。
//!
//! 社区配置里同一类内容叫法很多（电影 / 电影片 / 影片，电视剧 / 连续剧 / 剧集，
//! 大陆综艺 / 日韩综艺 / 综艺）。首页分类标签按本模块的分组键聚合，展示标签沿用
//! 第一次出现的原始叫法；分组外的分类（动作片、喜剧片……）按归一化片名各自成组。

/// 分类分组：
///
/// - 大类（`movie`、`series`、`variety`、`anime`、`doc`、`short`、`kids`、`music`、
///   `sport`、`live`）由内容类型决定，各站点的同类叫法聚到一组；
/// - 其余分类（题材、地区、年代）按归一化后的名字成组，名字相同才合并。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    /// 电影、电影片、影片、高清电影……
    Movie,
    /// 电视剧、连续剧、剧集……
    Series,
    /// 综艺、综艺节目、大陆综艺、日韩综艺……
    Variety,
    /// 动漫、动画、番剧、国产动漫、日韩动漫……
    Anime,
    /// 纪录片。
    Doc,
    /// 短剧、微短剧。
    Short,
    /// 少儿、儿童、亲子。
    Kids,
    /// 音乐、MV。
    Music,
    /// 体育、球赛。
    Sport,
    /// 直播。
    Live,
}

impl Group {
    /// 分组键：同一分组的所有叫法得到同一个键。
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Movie => "movie",
            Self::Series => "series",
            Self::Variety => "variety",
            Self::Anime => "anime",
            Self::Doc => "doc",
            Self::Short => "short",
            Self::Kids => "kids",
            Self::Music => "music",
            Self::Sport => "sport",
            Self::Live => "live",
        }
    }
}

/// 分类名 → 大类；不在大类里返回 `None`（按名字自己成组）。
///
/// 判定按「越具体越先」，避免「纪录片」被「片」吃掉、「短剧」被「剧」吃掉。
#[must_use]
pub fn group(name: &str) -> Option<Group> {
    let name = normalized(name);
    if name.is_empty() {
        return None;
    }
    if name.contains("纪录片") || name.contains("纪实") {
        return Some(Group::Doc);
    }
    if name.contains("短剧") || name.contains("微短剧") {
        return Some(Group::Short);
    }
    if name.contains("综艺") || name.contains("娱乐") {
        return Some(Group::Variety);
    }
    if name.contains("动漫") || name.contains("动画") || name.contains("番剧") {
        return Some(Group::Anime);
    }
    if name.contains("少儿")
        || name.contains("儿童")
        || name.contains("亲子")
        || name.contains("幼儿")
    {
        return Some(Group::Kids);
    }
    if name.contains("音乐") || name == "mv" {
        return Some(Group::Music);
    }
    if name.contains("体育") || name.contains("球赛") || name.contains("赛事") {
        return Some(Group::Sport);
    }
    if name == "直播" || name.contains("频道") && name.contains("电视") {
        return Some(Group::Live);
    }
    if name.contains("电视剧") || name.contains("连续剧") || name.contains("剧集") {
        return Some(Group::Series);
    }
    // 「片」单独用太宽（动作片、喜剧片各自是题材），只在明确的电影叫法上归大类。
    if name.contains("电影") || name.contains("影片") || name == "片" {
        return Some(Group::Movie);
    }
    None
}

/// 分类分组键：大类用固定键，其余用归一化分类名（同名才合并）。
#[must_use]
pub fn group_key(name: &str) -> String {
    match group(name) {
        Some(group) => group.key().to_owned(),
        None => normalized(name),
    }
}

/// 归一化：全角 ASCII 折半角，去空白与标点，转小写。
#[must_use]
pub fn normalized(name: &str) -> String {
    crate::work::title_key(name)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    /// 各站点对同一类内容的常见叫法聚成同一组。
    #[test]
    fn equivalent_names_share_a_group_key() {
        for (names, expected) in [
            (vec!["电影", "电影片", "影片", "高清电影"], "movie"),
            (vec!["电视剧", "连续剧", "剧集", "港台剧集"], "series"),
            (vec!["综艺", "大陆综艺", "日韩综艺", "综艺节目"], "variety"),
            (
                vec!["动漫", "国产动漫", "日韩动漫", "番剧", "动画片"],
                "anime",
            ),
            (vec!["纪录片", "纪实"], "doc"),
            (vec!["短剧", "微短剧"], "short"),
            (vec!["少儿", "儿童", "亲子"], "kids"),
            (vec!["体育", "球赛", "赛事"], "sport"),
        ] {
            let keys: Vec<String> = names.iter().map(|name| group_key(name)).collect();
            assert!(
                keys.iter().all(|key| key == expected),
                "{names:?} → {keys:?}，期望全是 {expected}"
            );
        }
    }

    /// 题材、地区分类各自成组，不被大类吃掉，也不互相合并。
    #[test]
    fn genre_categories_stay_apart() {
        let keys = ["动作片", "喜剧片", "爱情片", "国产剧", "美剧"].map(group_key);
        assert_eq!(keys[0], normalized("动作片"));
        assert_ne!(keys[0], keys[1], "动作片与喜剧片不能合并");
        assert_ne!(keys[0], "movie", "题材不能并进电影大类");
        assert_ne!(keys[3], "series", "国产剧单独成组，不并进电视剧");
    }

    /// 空白、全角与标点不影响分组。
    #[test]
    fn decorations_do_not_change_the_group() {
        assert_eq!(group_key(" 电影 "), group_key("【电影】"));
        assert_eq!(group_key("电影"), "movie");
    }

    /// 「片」这个泛指不能把所有题材吸进电影。
    #[test]
    fn generic_suffixes_do_not_over_group() {
        assert_eq!(group("爱情片"), None);
        assert_eq!(group("喜剧片"), None);
        assert_eq!(group_key("喜剧片"), normalized("喜剧片"));
    }
}
