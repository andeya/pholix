//! 观看历史策略。
//!
//! 只处理记录与剧集的匹配、进度写回和保存节流；落库与线程调度留在应用层。
//! `position`/`duration`/`opening`/`ending` 与 `History` 一样以毫秒存储。

use pholix_store::model::HistoryRecord;

use crate::SourceUrl;

/// 同一集的判定：URL 未解析时按剧集名，已解析时要求线路相同且来源地址等价。
#[must_use]
pub fn matches_episode(record: &HistoryRecord, flag: &str, name: &str, url: &str) -> bool {
    let previous = record.episode_url.as_deref().unwrap_or_default();
    let current_resolved = SourceUrl::is_resolved(url);
    let previous_resolved = SourceUrl::is_resolved(previous);
    if !previous_resolved && !current_resolved {
        let recorded = record.vod_remarks.as_deref().unwrap_or_default();
        return recorded.eq_ignore_ascii_case(name);
    }
    previous_resolved
        && current_resolved
        && record.vod_flag.as_deref() == Some(flag)
        && SourceUrl::same(previous, url)
}

/// 切换剧集：不匹配时把进度置为 `-1`（齐）。
pub fn update_episode(
    record: &mut HistoryRecord,
    flag: &str,
    name: &str,
    url: &str,
    match_id: bool,
) {
    let same = if match_id {
        record.episode_url.as_deref() == Some(url)
    } else {
        matches_episode(record, flag, name, url)
    };
    if !same {
        record.position = -1;
        record.duration = -1;
    }
    record.vod_flag = Some(flag.to_owned());
    record.vod_remarks = Some(name.to_owned());
    record.episode_url = Some(url.to_owned());
}

/// 进度写回；位置为负或时长非正时忽略。
pub fn apply_progress(record: &mut HistoryRecord, time: i64, position: i64, duration: i64) {
    if position < 0 || duration <= 0 {
        return;
    }
    record.create_time = time;
    record.position = position;
    record.duration = duration;
}

/// 记录是否具备保存条件。
#[must_use]
pub fn can_save(record: &HistoryRecord) -> bool {
    record.position >= 0 && record.duration > 0
}

/// 距离上次保存是否已超过 5 秒；`last_save` 为 Unix 毫秒。
#[must_use]
pub fn can_schedule_save(last_save: i64, now: i64) -> bool {
    now - last_save > 5_000
}

/// 续播位置（毫秒）：同一集且进度有效才返回。
#[must_use]
pub fn resume_ms(record: &HistoryRecord, episode_url: &str) -> Option<i64> {
    let same = record
        .episode_url
        .as_deref()
        .is_some_and(|previous| previous == episode_url || SourceUrl::same(previous, episode_url));
    (same && record.position > 0 && record.duration > 0).then_some(record.position)
}

/// 同名历史合并窗口（10 分钟，毫秒）。
const MERGE_WINDOW_MS: i64 = 10 * 60 * 1000;

/// 同名历史合并结果：目标记录要继承的片头/片尾，以及需要删除的旧记录键。
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SameNameMerge {
    pub opening: Option<i64>,
    pub ending: Option<i64>,
    pub delete_keys: Vec<String>,
}

/// 保存前合并同名历史：`items` 为同名历史（按时间倒序）。
/// 与 `target` 不同键、双方时长有效且差值不超过 10 分钟的旧记录把片头/片尾
/// 让给 `target`（目标已设置时不覆盖），随后被删除。
#[must_use]
pub fn merge_same_name(target: &HistoryRecord, items: &[HistoryRecord]) -> SameNameMerge {
    if target.duration <= 0 {
        return SameNameMerge::default();
    }
    let matches: Vec<&HistoryRecord> = items
        .iter()
        .filter(|item| item.key != target.key)
        .filter(|item| item.duration > 0)
        .filter(|item| (item.duration - target.duration).abs() <= MERGE_WINDOW_MS)
        .collect();
    let Some(first) = matches.first() else {
        return SameNameMerge::default();
    };
    SameNameMerge {
        opening: (target.opening == crate::skip::TIME_UNSET).then_some(first.opening),
        ending: (target.ending == crate::skip::TIME_UNSET).then_some(first.ending),
        delete_keys: matches.iter().map(|item| item.key.clone()).collect(),
    }
}

/// 观看记录（未起播）：清进度并刷新时间。
pub fn save_visit(record: &mut HistoryRecord, time: i64) {
    record.create_time = time;
    record.position = -1;
    record.duration = -1;
}

/// 豆瓣式「看过」记录：只刷新时间，保留已抓取的片头片尾。
pub fn save_disc_visit(record: &mut HistoryRecord, time: i64) {
    record.create_time = time;
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    fn history(key: &str, name: &str, year: Option<&str>, time: i64) -> HistoryRecord {
        HistoryRecord {
            key: key.to_owned(),
            vod_name: Some(name.to_owned()),
            vod_year: year.map(str::to_owned),
            create_time: time,
            ..HistoryRecord::default()
        }
    }

    /// 同一部作品两条记录（年份一边缺失）：只留最近一次，并按时间倒序。
    #[test]
    fn dedup_recent_keeps_newest_record_per_work() {
        let records = vec![
            history("a@@@1@@@0", "给阿姨的情书", None, 100),
            history("b@@@9@@@0", "给阿姨的情书", Some("2023"), 300),
            history("c@@@7@@@0", " 给阿姨的情书 ", Some("2023"), 200),
            history("d@@@5@@@0", "另一部", Some("2021"), 400),
        ];
        let kept = dedup_recent(records, 8);
        let names: Vec<&str> = kept.iter().filter_map(|r| r.vod_name.as_deref()).collect();
        assert_eq!(names, ["另一部", "给阿姨的情书"]);
        assert_eq!(kept[1].key, "b@@@9@@@0", "保留最近一次观看的那条");
    }

    /// 年份都已知且不同：视为不同作品，各自保留。
    #[test]
    fn dedup_recent_separates_known_different_years() {
        let records = vec![
            history("a@@@1@@@0", "美人鱼", Some("2016"), 100),
            history("b@@@2@@@0", "美人鱼", Some("1994"), 200),
        ];
        assert_eq!(dedup_recent(records, 8).len(), 2);
    }

    /// 片名缺失的记录按历史键判重，不误合并。
    #[test]
    fn dedup_recent_uses_key_when_title_missing() {
        let records = vec![
            history("a@@@1@@@0", "", None, 100),
            history("a@@@1@@@0", "", None, 200),
            history("b@@@2@@@0", "", None, 300),
        ];
        assert_eq!(dedup_recent(records, 8).len(), 2);
    }

    fn record(url: &str, name: &str, flag: &str) -> HistoryRecord {
        HistoryRecord {
            vod_flag: Some(flag.to_owned()),
            vod_remarks: Some(name.to_owned()),
            episode_url: Some(url.to_owned()),
            position: 70_000,
            duration: 1_800_000,
            ..HistoryRecord::default()
        }
    }

    #[test]
    fn plain_urls_match_by_episode_name() {
        let previous = record("https://a/1.m3u8", "第 1 集", "线路一");
        assert!(matches_episode(
            &previous,
            "线路一",
            "第 1 集",
            "https://cdn/1.m3u8"
        ));
        assert!(!matches_episode(
            &previous,
            "线路一",
            "第 2 集",
            "https://cdn/2.m3u8"
        ));
    }

    #[test]
    fn resolved_urls_require_the_same_source() {
        let source = |id: &str, target: &str| format!("source://episode?id={id}&target={target}");
        let previous = record(&source("a", "http%3A%2F%2Fx%2F1"), "第 1 集", "线路一");
        let same = source("a", "http%3A%2F%2Fx%2F1");
        assert!(matches_episode(&previous, "线路一", "第 1 集", &same));
        assert!(!matches_episode(
            &previous,
            "线路一",
            "第 1 集",
            &source("b", "http%3A%2F%2Fx%2F1")
        ));
        assert!(!matches_episode(&previous, "线路二", "第 1 集", &same));
    }

    #[test]
    fn switching_episodes_resets_progress() {
        let mut previous = record("https://a/1.m3u8", "第 1 集", "线路一");
        update_episode(
            &mut previous,
            "线路一",
            "第 2 集",
            "https://a/2.m3u8",
            false,
        );
        assert_eq!((previous.position, previous.duration), (-1, -1));
        assert_eq!(previous.vod_remarks.as_deref(), Some("第 2 集"));
    }

    #[test]
    fn progress_is_ignored_when_invalid() {
        let mut item = record("https://a/1.m3u8", "第 1 集", "线路一");
        apply_progress(&mut item, 10, -1, 1_000);
        apply_progress(&mut item, 10, 10, 0);
        assert_eq!(item.position, 70_000);
        apply_progress(&mut item, 10, 80_000, 1_800_000);
        assert_eq!((item.position, item.duration), (80_000, 1_800_000));
    }

    #[test]
    fn saving_requires_a_positive_duration_and_more_than_five_seconds() {
        let item = record("https://a/1.m3u8", "第 1 集", "线路一");
        assert!(can_save(&item));
        assert!(can_schedule_save(1_000, 6_500));
        assert!(!can_schedule_save(1_000, 6_000));
        let mut invalid = item;
        invalid.duration = 0;
        assert!(!can_save(&invalid));
    }

    #[test]
    fn resume_only_for_the_same_episode() {
        let item = record("https://a/1.m3u8", "第 1 集", "线路一");
        assert_eq!(resume_ms(&item, "https://a/1.m3u8"), Some(70_000));
        assert_eq!(resume_ms(&item, "https://a/2.m3u8"), None);
        let source = "source://episode?id=a&target=http%3A%2F%2Fx%2F1";
        let mut resolved = record(source, "第 1 集", "线路一");
        resolved.episode_url = Some(source.to_owned());
        assert_eq!(resume_ms(&resolved, source), Some(70_000));
    }

    #[test]
    fn visits_clear_progress() {
        let mut item = record("https://a/1.m3u8", "第 1 集", "线路一");
        save_visit(&mut item, 99);
        assert_eq!(
            (item.create_time, item.position, item.duration),
            (99, -1, -1)
        );
        let mut disc = record("https://a/1.m3u8", "第 1 集", "线路一");
        save_disc_visit(&mut disc, 99);
        assert_eq!((disc.create_time, disc.position), (99, 70_000));
    }

    #[test]
    fn same_name_merge_inherits_skip_values_and_drops_duplicates() {
        let mut target = record("https://a/2.m3u8", "第 2 集", "线路一");
        target.key = "new".to_owned();
        target.opening = crate::skip::TIME_UNSET;
        target.ending = crate::skip::TIME_UNSET;
        let mut first = record("https://a/1.m3u8", "第 1 集", "线路一");
        first.key = "old-1".to_owned();
        first.opening = 30_000;
        first.ending = 60_000;
        let mut second = record("https://a/0.m3u8", "第 0 集", "线路一");
        second.key = "old-2".to_owned();
        second.opening = 90_000;
        let merged = merge_same_name(&target, &[first.clone(), second.clone(), target.clone()]);
        assert_eq!(merged.opening, Some(30_000));
        assert_eq!(merged.ending, Some(60_000));
        assert_eq!(
            merged.delete_keys,
            vec!["old-1".to_owned(), "old-2".to_owned()],
            "同键与自身不参与合并"
        );

        target.opening = 5_000;
        let kept = merge_same_name(&target, &[first.clone()]);
        assert_eq!(kept.opening, None, "已设置的片头不被覆盖");
        assert_eq!(kept.ending, Some(60_000));

        let mut far = first.clone();
        far.duration += MERGE_WINDOW_MS + 1;
        let outside = merge_same_name(&target, &[far]);
        assert!(outside.delete_keys.is_empty());
        assert_eq!(outside.opening, None);

        let mut invalid = first;
        invalid.duration = 0;
        assert!(merge_same_name(&target, &[invalid]).delete_keys.is_empty());
    }
}

#[cfg(test)]
mod dedup_tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    fn history(key: &str, name: &str, year: Option<&str>, time: i64) -> HistoryRecord {
        HistoryRecord {
            key: key.to_owned(),
            vod_name: Some(name.to_owned()),
            vod_year: year.map(str::to_owned),
            create_time: time,
            ..HistoryRecord::default()
        }
    }

    /// 同一部作品两条记录（年份一边缺失）：只留最近一次，并按时间倒序。
    #[test]
    fn dedup_recent_keeps_newest_record_per_work() {
        let records = vec![
            history("a@@@1@@@0", "给阿姨的情书", None, 100),
            history("b@@@9@@@0", "给阿姨的情书", Some("2023"), 300),
            history("c@@@7@@@0", " 给阿姨的情书 ", Some("2023"), 200),
            history("d@@@5@@@0", "另一部", Some("2021"), 400),
        ];
        let kept = dedup_recent(records, 8);
        let names: Vec<&str> = kept.iter().filter_map(|r| r.vod_name.as_deref()).collect();
        assert_eq!(names, ["另一部", "给阿姨的情书"]);
        assert_eq!(kept[1].key, "b@@@9@@@0", "保留最近一次观看的那条");
    }

    /// 年份都已知且不同：视为不同作品，各自保留。
    #[test]
    fn dedup_recent_separates_known_different_years() {
        let records = vec![
            history("a@@@1@@@0", "美人鱼", Some("2016"), 100),
            history("b@@@2@@@0", "美人鱼", Some("1994"), 200),
        ];
        assert_eq!(dedup_recent(records, 8).len(), 2);
    }

    /// 片名缺失的记录按历史键判重，不误合并。
    #[test]
    fn dedup_recent_uses_key_when_title_missing() {
        let records = vec![
            history("a@@@1@@@0", "", None, 100),
            history("a@@@1@@@0", "", None, 200),
            history("b@@@2@@@0", "", None, 300),
        ];
        assert_eq!(dedup_recent(records, 8).len(), 2);
    }

    fn record(url: &str, name: &str, flag: &str) -> HistoryRecord {
        HistoryRecord {
            vod_flag: Some(flag.to_owned()),
            vod_remarks: Some(name.to_owned()),
            episode_url: Some(url.to_owned()),
            position: 70_000,
            duration: 1_800_000,
            ..HistoryRecord::default()
        }
    }

    #[test]
    fn plain_urls_match_by_episode_name() {
        let previous = record("https://a/1.m3u8", "第 1 集", "线路一");
        assert!(matches_episode(
            &previous,
            "线路一",
            "第 1 集",
            "https://cdn/1.m3u8"
        ));
        assert!(!matches_episode(
            &previous,
            "线路一",
            "第 2 集",
            "https://cdn/2.m3u8"
        ));
    }

    #[test]
    fn resolved_urls_require_the_same_source() {
        let source = |id: &str, target: &str| format!("source://episode?id={id}&target={target}");
        let previous = record(&source("a", "http%3A%2F%2Fx%2F1"), "第 1 集", "线路一");
        let same = source("a", "http%3A%2F%2Fx%2F1");
        assert!(matches_episode(&previous, "线路一", "第 1 集", &same));
        assert!(!matches_episode(
            &previous,
            "线路一",
            "第 1 集",
            &source("b", "http%3A%2F%2Fx%2F1")
        ));
        assert!(!matches_episode(&previous, "线路二", "第 1 集", &same));
    }

    #[test]
    fn switching_episodes_resets_progress() {
        let mut previous = record("https://a/1.m3u8", "第 1 集", "线路一");
        update_episode(
            &mut previous,
            "线路一",
            "第 2 集",
            "https://a/2.m3u8",
            false,
        );
        assert_eq!((previous.position, previous.duration), (-1, -1));
        assert_eq!(previous.vod_remarks.as_deref(), Some("第 2 集"));
    }

    #[test]
    fn progress_is_ignored_when_invalid() {
        let mut item = record("https://a/1.m3u8", "第 1 集", "线路一");
        apply_progress(&mut item, 10, -1, 1_000);
        apply_progress(&mut item, 10, 10, 0);
        assert_eq!(item.position, 70_000);
        apply_progress(&mut item, 10, 80_000, 1_800_000);
        assert_eq!((item.position, item.duration), (80_000, 1_800_000));
    }

    #[test]
    fn saving_requires_a_positive_duration_and_more_than_five_seconds() {
        let item = record("https://a/1.m3u8", "第 1 集", "线路一");
        assert!(can_save(&item));
        assert!(can_schedule_save(1_000, 6_500));
        assert!(!can_schedule_save(1_000, 6_000));
        let mut invalid = item;
        invalid.duration = 0;
        assert!(!can_save(&invalid));
    }

    #[test]
    fn resume_only_for_the_same_episode() {
        let item = record("https://a/1.m3u8", "第 1 集", "线路一");
        assert_eq!(resume_ms(&item, "https://a/1.m3u8"), Some(70_000));
        assert_eq!(resume_ms(&item, "https://a/2.m3u8"), None);
        let source = "source://episode?id=a&target=http%3A%2F%2Fx%2F1";
        let mut resolved = record(source, "第 1 集", "线路一");
        resolved.episode_url = Some(source.to_owned());
        assert_eq!(resume_ms(&resolved, source), Some(70_000));
    }

    #[test]
    fn visits_clear_progress() {
        let mut item = record("https://a/1.m3u8", "第 1 集", "线路一");
        save_visit(&mut item, 99);
        assert_eq!(
            (item.create_time, item.position, item.duration),
            (99, -1, -1)
        );
        let mut disc = record("https://a/1.m3u8", "第 1 集", "线路一");
        save_disc_visit(&mut disc, 99);
        assert_eq!((disc.create_time, disc.position), (99, 70_000));
    }

    #[test]
    fn same_name_merge_inherits_skip_values_and_drops_duplicates() {
        let mut target = record("https://a/2.m3u8", "第 2 集", "线路一");
        target.key = "new".to_owned();
        target.opening = crate::skip::TIME_UNSET;
        target.ending = crate::skip::TIME_UNSET;
        let mut first = record("https://a/1.m3u8", "第 1 集", "线路一");
        first.key = "old-1".to_owned();
        first.opening = 30_000;
        first.ending = 60_000;
        let mut second = record("https://a/0.m3u8", "第 0 集", "线路一");
        second.key = "old-2".to_owned();
        second.opening = 90_000;
        let merged = merge_same_name(&target, &[first.clone(), second.clone(), target.clone()]);
        assert_eq!(merged.opening, Some(30_000));
        assert_eq!(merged.ending, Some(60_000));
        assert_eq!(
            merged.delete_keys,
            vec!["old-1".to_owned(), "old-2".to_owned()],
            "同键与自身不参与合并"
        );

        target.opening = 5_000;
        let kept = merge_same_name(&target, &[first.clone()]);
        assert_eq!(kept.opening, None, "已设置的片头不被覆盖");
        assert_eq!(kept.ending, Some(60_000));

        let mut far = first.clone();
        far.duration += MERGE_WINDOW_MS + 1;
        let outside = merge_same_name(&target, &[far]);
        assert!(outside.delete_keys.is_empty());
        assert_eq!(outside.opening, None);

        let mut invalid = first;
        invalid.duration = 0;
        assert!(merge_same_name(&target, &[invalid]).delete_keys.is_empty());
    }
}

/// 历史列表去重 + 按观看时间倒序：同一作品只保留最近一次，`limit` 截断。
///
/// 同一个作品可能以不同的历史键落库（片名写法、年份缺失、跨来源自动换源），
/// 列表上就会重复。这里按片名归一化后合并，保留 `create_time` 最新的那一条。
#[must_use]
pub fn dedup_recent(mut records: Vec<HistoryRecord>, limit: usize) -> Vec<HistoryRecord> {
    records.sort_by_key(|record| std::cmp::Reverse(record.create_time));
    let mut kept: Vec<HistoryRecord> = Vec::with_capacity(records.len().min(limit));
    for record in records {
        if kept.iter().any(|existing| same_work(existing, &record)) {
            continue;
        }
        kept.push(record);
        if kept.len() >= limit {
            break;
        }
    }
    kept
}

/// 两条历史是否同一部作品：片名归一化后相同，年份都已知且不同则视为不同作品。
fn same_work(left: &HistoryRecord, right: &HistoryRecord) -> bool {
    let title = work_title(left);
    let other = work_title(right);
    match (title, other) {
        (Some(title), Some(other)) => {
            title == other
                && (left_year(left) == left_year(right)
                    || left_year(left).is_none()
                    || left_year(right).is_none())
        }
        // 片名缺失的记录按历史键判重。
        _ => !left.key.is_empty() && left.key == right.key,
    }
}

fn work_title(record: &HistoryRecord) -> Option<String> {
    record
        .vod_name
        .as_deref()
        .map(pholix_core::work::title_key)
        .filter(|title| !title.is_empty())
}

fn left_year(record: &HistoryRecord) -> Option<i32> {
    record
        .vod_year
        .as_deref()
        .map(|year| {
            year.chars()
                .filter(char::is_ascii_digit)
                .collect::<String>()
        })
        .and_then(|digits| {
            (0..digits.len().saturating_sub(3))
                .find_map(|start| digits[start..start + 4].parse::<i32>().ok())
        })
        .filter(|year| (1900..=2100).contains(year))
}
