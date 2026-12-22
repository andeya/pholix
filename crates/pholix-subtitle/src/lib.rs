//! 字幕解析（SRT/VTT/ASS）与当前字幕查询。
//!
//! 只做文本轨：输入字幕文件内容，产出按开始时间排序的 `Cue`；
//! 播放器把 `clip.time()` 传进来取当前句。服务端搜索协议见 [`service`]。翻译与 OCR 未移植。

pub mod archive;
pub mod service;

pub use archive::decode;

/// 一条字幕。
#[derive(Debug, Clone, PartialEq)]
pub struct Cue {
    /// 开始时间（秒）。
    pub start: f64,
    /// 结束时间（秒）。
    pub end: f64,
    /// 文本（多行用 `\n`）。
    pub text: String,
}

/// 字幕格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Srt,
    Vtt,
    Ass,
}

impl Format {
    /// 由文件扩展名或站点 `format` 字段推断；未知返回 `None`。
    #[must_use]
    pub fn detect(name: &str) -> Option<Self> {
        let ext = name.rsplit('.').next()?.to_ascii_lowercase();
        match ext.as_str() {
            "srt" => Some(Self::Srt),
            "vtt" => Some(Self::Vtt),
            "ass" | "ssa" => Some(Self::Ass),
            _ => None,
        }
    }
}

/// 按格式解析；空文本返回空列表。
///
/// # Errors
/// 格式不支持。
pub fn parse(content: &str, format: Format) -> Result<Vec<Cue>, String> {
    let mut cues = match format {
        Format::Srt => parse_srt(content),
        Format::Vtt => parse_vtt(content),
        Format::Ass => parse_ass(content),
    };
    cues.retain(|cue| cue.end > cue.start && !cue.text.trim().is_empty());
    cues.sort_by(|a, b| a.start.total_cmp(&b.start));
    Ok(cues)
}

/// 当前时间对应的字幕文本；区间为 `[start, end)`。
#[must_use]
pub fn active(cues: &[Cue], time: f64) -> Option<&str> {
    cues.iter()
        .find(|cue| time >= cue.start && time < cue.end)
        .map(|cue| cue.text.as_str())
}

/// SRT：序号、`00:00:01,000 --> 00:00:02,000`、文本。
fn parse_srt(content: &str) -> Vec<Cue> {
    parse_blocks(content, false)
}

/// VTT：`WEBVTT` 头、可选 cue id、时间戳用 `.`，可带设置。
fn parse_vtt(content: &str) -> Vec<Cue> {
    let body = content
        .strip_prefix('\u{feff}')
        .unwrap_or(content)
        .trim_start();
    let body = body
        .lines()
        .skip_while(|line| !line.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    parse_blocks(&body, true)
}

/// 通用块解析：时间行含 `-->`，其后到空行为文本。
fn parse_blocks(content: &str, _allow_settings: bool) -> Vec<Cue> {
    let mut cues = Vec::new();
    let mut lines = content.lines().peekable();
    while let Some(line) = lines.next() {
        let line = line.trim();
        let Some((left, right)) = line.split_once("-->") else {
            continue;
        };
        let Some(start) = timestamp(left.trim()) else {
            continue;
        };
        let end_text = right
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_owned();
        let Some(end) = timestamp(&end_text) else {
            continue;
        };
        let mut text = Vec::new();
        while let Some(next) = lines.peek() {
            if next.trim().is_empty() {
                break;
            }
            text.push(lines.next().unwrap_or_default().trim().to_owned());
        }
        cues.push(Cue {
            start,
            end,
            text: text.join("\n"),
        });
    }
    cues
}

/// `hh:mm:ss,mmm` / `mm:ss.mmm` / `hh:mm:ss.mmm`。
fn timestamp(text: &str) -> Option<f64> {
    let text = text.replace(',', ".");
    let parts: Vec<&str> = text.split(':').collect();
    let seconds = match parts.as_slice() {
        [h, m, _s] => h.parse::<f64>().ok()? * 3600.0 + m.parse::<f64>().ok()? * 60.0,
        [m, _s] => m.parse::<f64>().ok()? * 60.0,
        _ => return None,
    };
    parts
        .last()
        .and_then(|last| last.parse::<f64>().ok())
        .map(|s| (seconds + s).max(0.0))
}

/// ASS/SSA：`Dialogue: layer,start,end,style,name,margin,eff,text`。
fn parse_ass(content: &str) -> Vec<Cue> {
    let mut cues = Vec::new();
    for line in content.lines() {
        let Some(rest) = line.trim().strip_prefix("Dialogue:") else {
            continue;
        };
        let fields: Vec<&str> = rest.splitn(10, ',').collect();
        if fields.len() < 10 {
            continue;
        }
        let Some(start) = ass_time(fields.get(1).copied().unwrap_or_default().trim()) else {
            continue;
        };
        let Some(end) = ass_time(fields.get(2).copied().unwrap_or_default().trim()) else {
            continue;
        };
        let text = strip_ass_tags(fields.get(9).copied().unwrap_or_default());
        cues.push(Cue { start, end, text });
    }
    cues
}

/// `h:mm:ss.cc`。
fn ass_time(text: &str) -> Option<f64> {
    let parts: Vec<&str> = text.split(':').collect();
    let [h, m, s] = parts.as_slice() else {
        return None;
    };
    Some(h.parse::<f64>().ok()? * 3600.0 + m.parse::<f64>().ok()? * 60.0 + s.parse::<f64>().ok()?)
}

/// 去掉 `{\...}` 样式块，`\N`/`\n` 换成换行，`\h` 换成空格。
fn strip_ass_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '{' => {
                for inner in chars.by_ref() {
                    if inner == '}' {
                        break;
                    }
                }
            }
            '\\' => match chars.next() {
                Some('N' | 'n') => out.push('\n'),
                Some('h') => out.push(' '),
                Some(other) => out.push(other),
                None => {}
            },
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn srt_parses_and_finds_active() {
        let srt = "1\n00:00:01,500 --> 00:00:03,000\n第一句\n\n2\n00:00:04,000 --> 00:00:05,000\n第二句\n第二行\n";
        let cues = parse(srt, Format::Srt).unwrap();
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].start, 1.5);
        assert_eq!(cues[1].text, "第二句\n第二行");
        assert_eq!(active(&cues, 2.0), Some("第一句"));
        assert_eq!(active(&cues, 3.0), None);
    }

    #[test]
    fn vtt_parses_ids_and_settings() {
        let vtt = "WEBVTT\n\nintro\n00:01.000 --> 00:02.500 align:start\n你好\n";
        let cues = parse(vtt, Format::Vtt).unwrap();
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].start, 1.0);
        assert_eq!(cues[0].end, 2.5);
        assert_eq!(cues[0].text, "你好");
    }

    #[test]
    fn ass_strips_style_and_escapes_newlines() {
        let ass = "[Events]\nDialogue: 0,0:00:01.00,0:00:02.50,Default,,0,0,0,,{\\i1}甲\\N乙\n";
        let cues = parse(ass, Format::Ass).unwrap();
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].start, 1.0);
        assert_eq!(cues[0].text, "甲\n乙");
        assert_eq!(Format::detect("a.SRT"), Some(Format::Srt));
    }
}
