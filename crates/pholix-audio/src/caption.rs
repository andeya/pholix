//! 实时字幕累积：把转写片段拼成带时间的字幕行。
//!
//! 把流式转写的增量合并成
//! 可显示的字幕行，并按时间顺序落进字幕轨。

/// 一条实时字幕。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caption {
    /// 起点（毫秒）。
    pub start_ms: u64,
    /// 终点（毫秒）。
    pub end_ms: u64,
    /// 文本，已去掉首尾空白。
    pub text: String,
}

/// 相邻片段合并的时间上限：间隔小于它就认为是同一行。
pub const MERGE_GAP_MS: u64 = 400;

/// 字幕行补足的最短显示时长（毫秒）；服务端未给结束时间时也不会一闪而过。
pub const MIN_HOLD_MS: u64 = 1_500;

/// 规范化文本：去首尾空白、压缩连续空白；空串返回 `None`。
pub fn normalize(text: &str) -> Option<String> {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!collapsed.is_empty()).then_some(collapsed)
}

/// 把流式片段合并成字幕行；空文本被丢弃，间隔不超过 [`MERGE_GAP_MS`] 的相邻片段接续。
pub fn merge(segments: impl IntoIterator<Item = (u64, u64, String)>) -> Vec<Caption> {
    let mut captions: Vec<Caption> = Vec::new();
    for (start_ms, end_ms, text) in segments {
        let Some(text) = normalize(&text) else {
            continue;
        };
        let end_ms = end_ms.max(start_ms);
        match captions.last_mut() {
            Some(last) if start_ms <= last.end_ms + MERGE_GAP_MS => {
                if !last.text.is_empty() {
                    last.text.push(' ');
                }
                last.text.push_str(&text);
                last.end_ms = last.end_ms.max(end_ms);
            }
            _ => captions.push(Caption {
                start_ms,
                end_ms,
                text,
            }),
        }
    }
    captions
}

/// 累积器：流式转写按到达顺序追加，可随时取出已定稿的字幕。
#[derive(Debug, Default)]
pub struct Captions {
    segments: Vec<(u64, u64, String)>,
}

impl Captions {
    /// 追加一段转写结果（时间相对播放起点）。
    pub fn push(&mut self, start_ms: u64, end_ms: u64, text: impl Into<String>) {
        self.segments.push((start_ms, end_ms, text.into()));
    }

    /// 取当前字幕行的非破坏快照：按起点排序合并，并补足显示时长。
    #[must_use]
    pub fn snapshot(&self) -> Vec<Caption> {
        finalize(self.segments.clone())
    }

    /// 取出并清空当前的字幕行；同样排序合并并补足显示时长。
    pub fn take(&mut self) -> Vec<Caption> {
        finalize(std::mem::take(&mut self.segments))
    }

    /// 丢弃起点不早于 `start_ms` 的片段（播放跳转后重译该位置之后的音频）。
    pub fn truncate_from(&mut self, start_ms: u64) {
        self.segments.retain(|(start, _, _)| *start < start_ms);
    }

    /// 清空全部片段。
    pub fn clear(&mut self) {
        self.segments.clear();
    }

    /// 已累积的片段数。
    pub fn len(&self) -> usize {
        self.segments.len()
    }

    /// 是否还没有片段。
    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }
}

/// 排序 → 合并 → 补足显示时长；行尾不越过下一行起点，避免上一行遮住下一行。
fn finalize(mut segments: Vec<(u64, u64, String)>) -> Vec<Caption> {
    segments.sort_by_key(|(start_ms, _, _)| *start_ms);
    let mut captions = merge(segments);
    for index in 0..captions.len() {
        let start = captions[index].start_ms;
        let mut end = captions[index].end_ms.max(start + MIN_HOLD_MS);
        if let Some(next) = captions.get(index + 1) {
            end = end.min(next.start_ms).max(start + 1);
        }
        captions[index].end_ms = end;
    }
    captions
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cap(start: u64, end: u64, text: &str) -> Caption {
        Caption {
            start_ms: start,
            end_ms: end,
            text: text.to_owned(),
        }
    }

    #[test]
    fn normalizes_whitespace_and_drops_empty() {
        assert_eq!(normalize("  a   b \n c ").as_deref(), Some("a b c"));
        assert_eq!(normalize("   "), None);
    }

    #[test]
    fn adjacent_segments_merge_into_one_line() {
        let captions = merge(vec![
            (1_000, 1_400, "你好".to_owned()),
            (1_500, 1_900, " 世界 ".to_owned()),
            (2_600, 3_000, "再见".to_owned()),
        ]);
        assert_eq!(
            captions,
            vec![cap(1_000, 1_900, "你好 世界"), cap(2_600, 3_000, "再见")]
        );
    }

    #[test]
    fn empty_pieces_do_not_open_a_line() {
        let captions = merge(vec![
            (100, 200, String::new()),
            (300, 400, "  ".to_owned()),
            (500, 900, "ok".to_owned()),
        ]);
        assert_eq!(captions, vec![cap(500, 900, "ok")]);
    }

    #[test]
    fn accumulator_takes_what_it_collected() {
        let mut captions = Captions::default();
        assert!(captions.is_empty());
        captions.push(0, 400, "a");
        captions.push(450, 800, "b");
        let taken = captions.take();
        assert_eq!(
            taken,
            vec![cap(0, MIN_HOLD_MS, "a b")],
            "末行补足最短显示时长"
        );
        assert!(captions.is_empty(), "取走后应清空");
    }

    #[test]
    fn snapshot_keeps_segments_and_sorts_by_start() {
        let mut captions = Captions::default();
        captions.push(2_000, 2_400, "later");
        captions.push(0, 300, "first");
        let snap = captions.snapshot();
        assert_eq!(snap.len(), 2);
        assert_eq!(snap[0].text, "first");
        assert_eq!(snap[1].text, "later");
        assert_eq!(captions.len(), 2, "快照不破坏累积器");
        assert_eq!(captions.snapshot(), snap, "重复快照结果一致");
    }

    #[test]
    fn held_lines_stop_at_the_next_line() {
        let captions = merge(vec![
            (0, 0, "one".to_owned()),
            (700, 700, "two".to_owned()),
            (5_000, 5_000, "three".to_owned()),
        ]);
        let mut accumulator = Captions::default();
        for (start, end, text) in [(0, 0, "one"), (700, 700, "two"), (5_000, 5_000, "three")] {
            accumulator.push(start, end, text);
        }
        let snap = accumulator.snapshot();
        assert_eq!(captions.len(), 3);
        assert_eq!(
            snap,
            vec![
                cap(0, 700, "one"),
                cap(700, 2_200, "two"),
                cap(5_000, 6_500, "three"),
            ]
        );
    }

    #[test]
    fn truncate_from_drops_segments_at_or_after_the_position() {
        let mut captions = Captions::default();
        captions.push(0, 200, "keep");
        captions.push(500, 700, "drop");
        captions.push(900, 1_100, "also drop");
        captions.truncate_from(500);
        assert_eq!(captions.snapshot(), vec![cap(0, MIN_HOLD_MS, "keep")]);
        captions.clear();
        assert!(captions.is_empty());
    }

    #[test]
    fn end_time_never_precedes_start_time() {
        let captions = merge(vec![(900, 800, "x".to_owned())]);
        assert_eq!(captions, vec![cap(900, 900, "x")]);
    }
}
