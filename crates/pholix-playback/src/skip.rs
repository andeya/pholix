//! 跳过区间（TV `SkipSegment` / `VodSkipPolicy`）。
//!
//! 时间单位是毫秒；`end == None` 表示「到片尾」。

use pholix_core::model::SkipSegment;

/// 区间类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// 片头。
    Opening,
    /// 片中（广告等）。
    Middle,
    /// 片尾。
    Ending,
}

/// 校验过的跳过区间。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    pub kind: Kind,
    pub start: i64,
    pub end: Option<i64>,
}

impl Segment {
    /// 由站点载荷转换；无效条目返回 `None`。
    #[must_use]
    pub fn from_model(segment: &SkipSegment) -> Option<Self> {
        let kind = match segment.kind.as_str() {
            "opening" => Kind::Opening,
            "middle" => Kind::Middle,
            "ending" => Kind::Ending,
            _ => return None,
        };
        let start = segment.start.unwrap_or(-1);
        if start < 0 {
            return None;
        }
        let end = segment.end;
        let valid = match end {
            Some(end) => end > start,
            None => kind == Kind::Ending && start > 0,
        };
        valid.then_some(Self { kind, start, end })
    }

    /// 位置是否落在区间内（`[start, end)`，无 `end` 时到片尾）。
    #[must_use]
    pub fn contains(&self, position: i64) -> bool {
        position >= self.start && self.end.is_none_or(|end| position < end)
    }

    /// 区间终点；无 `end` 时用媒体总时长。
    #[must_use]
    pub fn end_or(&self, duration: i64) -> i64 {
        self.end.unwrap_or(duration)
    }
}

/// 当前命中的区间。
#[must_use]
pub fn active(segments: &[Segment], position: i64) -> Option<Segment> {
    segments
        .iter()
        .copied()
        .find(|segment| segment.contains(position))
}

/// 续播起点：`resume` 落在某个 `start == 0` 的片头区间时，直接跳到片头末尾。
#[must_use]
pub fn resume_position(segments: &[Segment], resume: i64) -> i64 {
    let opening = segments
        .iter()
        .filter(|segment| segment.kind == Kind::Opening && segment.start == 0)
        .filter(|segment| segment.contains(resume))
        .map(|segment| segment.end_or(resume))
        .reduce(i64::max);
    opening.map_or(resume, |end| end.max(resume))
}

/// 起播位置：片头与续播取较大值。
///
/// `opening_ms > 0` 是用户在历史里设置的固定片头时长（TV `History.getOpening`），
/// 否则（0 表示自动）从站点载荷里找 `start == 0` 的片头区间。
#[must_use]
pub fn start_position(segments: &[Segment], opening_ms: i64, resume_ms: i64) -> i64 {
    let opening = if opening_ms > 0 {
        opening_ms
    } else {
        segments
            .iter()
            .filter(|segment| segment.kind == Kind::Opening && segment.start == 0)
            .map(|segment| segment.end_or(0))
            .max()
            .unwrap_or(0)
    };
    opening.max(resume_ms).max(0)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    fn raw(kind: &str, start: Option<i64>, end: Option<i64>) -> SkipSegment {
        SkipSegment {
            kind: kind.to_owned(),
            start,
            end,
        }
    }

    #[test]
    fn validity_follows_tv_rules() {
        assert!(Segment::from_model(&raw("opening", Some(0), Some(90_000))).is_some());
        assert!(Segment::from_model(&raw("opening", Some(0), None)).is_none());
        assert!(Segment::from_model(&raw("ending", Some(0), None)).is_none());
        assert!(Segment::from_model(&raw("ending", Some(1_300_000), None)).is_some());
        assert!(Segment::from_model(&raw("middle", Some(5), Some(5))).is_none());
        assert!(Segment::from_model(&raw("other", Some(0), Some(1))).is_none());
    }

    #[test]
    fn contains_is_half_open() {
        let segment = Segment::from_model(&raw("middle", Some(1_000), Some(2_000))).unwrap();
        assert!(!segment.contains(999));
        assert!(segment.contains(1_000));
        assert!(segment.contains(1_999));
        assert!(!segment.contains(2_000));
        assert_eq!(segment.end_or(9_999), 2_000);
    }

    #[test]
    fn start_position_merges_opening_and_resume() {
        let segments = [
            Segment::from_model(&raw("opening", Some(0), Some(90_000))).unwrap(),
            Segment::from_model(&raw("ending", Some(1_300_000), None)).unwrap(),
        ];
        assert_eq!(start_position(&segments, 0, 0), 90_000);
        assert_eq!(start_position(&segments, 0, 120_000), 120_000);
        assert_eq!(start_position(&segments, 15_000, 5_000), 15_000);
        assert_eq!(start_position(&[], 0, 5_000), 5_000);
        assert_eq!(start_position(&segments, 0, -1), 90_000);
    }

    #[test]
    fn resume_skips_an_opening_that_covers_the_position() {
        let segments: Vec<Segment> = [
            raw("opening", Some(0), Some(90_000)),
            raw("ending", Some(1_300_000), None),
        ]
        .iter()
        .filter_map(Segment::from_model)
        .collect();
        assert_eq!(resume_position(&segments, 30_000), 90_000);
        assert_eq!(resume_position(&segments, 120_000), 120_000);
        assert_eq!(
            active(&segments, 1_400_000).unwrap().end_or(1_500_000),
            1_500_000
        );
    }
}
