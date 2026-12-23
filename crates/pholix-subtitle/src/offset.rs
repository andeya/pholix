//! 字幕/音轨偏移限制（TV `utils/SubtitleOffsetUtil`）。
//!
//! TV 通过 Media3 `SubtitleOffsets` 把主/副字幕偏移交给播放器；这里只移植
//! 偏移累加、溢出与上限判断。

/// 主/副字幕偏移上限（毫秒）：`SubtitleOffsetUtil.MAX_OFFSET_MS`。
pub const MAX_OFFSET_MS: i64 = 300_000;

/// 音轨翻译偏移上限（毫秒）：`SubtitleOffsetUtil.MAX_AUDIO_TRANSLATION_OFFSET_MS`。
pub const MAX_AUDIO_TRANSLATION_OFFSET_MS: i64 = 5_000;

/// 在上一偏移上累加 `delta_ms`；溢出或超出 `[-MAX_OFFSET_MS, MAX_OFFSET_MS]` 返回 `None`。
#[must_use]
pub fn shift(previous_ms: i64, delta_ms: i64) -> Option<i64> {
    let result = previous_ms.checked_add(delta_ms)?;
    (-MAX_OFFSET_MS..=MAX_OFFSET_MS)
        .contains(&result)
        .then_some(result)
}

/// 同时更新主/副字幕偏移；任一被要求更新的轨道越界或溢出时整体失败。
#[must_use]
pub fn shift_tracks(
    primary_ms: i64,
    secondary_ms: i64,
    delta_ms: i64,
    primary: bool,
    secondary: bool,
) -> Option<(i64, i64)> {
    let main = if primary {
        shift(primary_ms, delta_ms)?
    } else {
        primary_ms
    };
    let sub = if secondary {
        shift(secondary_ms, delta_ms)?
    } else {
        secondary_ms
    };
    Some((main, sub))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn shift_clamps_at_both_limits_and_detects_overflow() {
        assert_eq!(shift(0, 500), Some(500));
        assert_eq!(shift(MAX_OFFSET_MS - 100, 100), Some(MAX_OFFSET_MS));
        assert_eq!(shift(MAX_OFFSET_MS, 1), None);
        assert_eq!(shift(-MAX_OFFSET_MS, -1), None);
        assert_eq!(shift(i64::MAX, 1), None);
        assert_eq!(shift(0, 0), Some(0));
    }

    #[test]
    fn shift_tracks_only_touches_requested_tracks() {
        assert_eq!(
            shift_tracks(1_000, -2_000, 500, true, false),
            Some((1_500, -2_000))
        );
        assert_eq!(
            shift_tracks(1_000, -2_000, 500, false, true),
            Some((1_000, -1_500))
        );
        assert_eq!(
            shift_tracks(1_000, -2_000, 500, true, true),
            Some((1_500, -1_500))
        );
        assert_eq!(shift_tracks(MAX_OFFSET_MS, 0, 1, true, false), None);
        assert_eq!(
            shift_tracks(MAX_OFFSET_MS, 0, 1, false, false),
            Some((MAX_OFFSET_MS, 0))
        );
    }
}
