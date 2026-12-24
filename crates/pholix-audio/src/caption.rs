//! 实时字幕累积：把转写片段拼成带时间的字幕行。
//!
//! TV 对应 `player/audio/AudioCaptionBuffer.java`：把流式转写的增量合并成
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

    /// 取出并清空当前的字幕行。
    pub fn take(&mut self) -> Vec<Caption> {
        merge(std::mem::take(&mut self.segments))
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
        assert_eq!(taken, vec![cap(0, 800, "a b")]);
        assert!(captions.is_empty(), "取走后应清空");
    }

    #[test]
    fn end_time_never_precedes_start_time() {
        let captions = merge(vec![(900, 800, "x".to_owned())]);
        assert_eq!(captions, vec![cap(900, 900, "x")]);
    }
}
