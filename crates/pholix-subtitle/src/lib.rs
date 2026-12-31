//! 字幕解析（SRT/VTT/ASS/TTML）与当前字幕查询。
//!
//! 只做文本轨：输入字幕文件内容，产出按开始时间排序的 `Cue`；
//! 播放器把 `clip.time()` 传进来取当前句。服务端搜索协议见 [`service`]，翻译请求/解析与模型列表见 [`translate`]；OCR 暂不支持。

pub mod archive;
pub mod offset;
pub mod service;
pub mod translate;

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
    Ttml,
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
            "ttml" | "dfxp" | "xml" => Some(Self::Ttml),
            _ => None,
        }
    }
}

/// 字幕文本或压缩包无法解析。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtitleError(String);

impl SubtitleError {
    /// 用一条说明构造错误。
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }

    /// 底层消息。
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for SubtitleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SubtitleError {}

impl From<String> for SubtitleError {
    fn from(message: String) -> Self {
        Self(message)
    }
}

impl From<&str> for SubtitleError {
    fn from(message: &str) -> Self {
        Self(message.to_owned())
    }
}

/// 按格式解析；空文本返回空列表。
///
/// # Errors
/// 格式不支持。
pub fn parse(content: &str, format: Format) -> Result<Vec<Cue>, SubtitleError> {
    let mut cues = match format {
        Format::Srt => parse_srt(content),
        Format::Vtt => parse_vtt(content),
        Format::Ass => parse_ass(content),
        Format::Ttml => parse_ttml(content),
    };
    cues.retain(|cue| cue.end > cue.start && !cue.text.trim().is_empty());
    cues.sort_by(|a, b| a.start.total_cmp(&b.start));
    Ok(cues)
}

/// 当前时间对应的字幕文本；区间为 `[start, end)`。
///
/// `cues` 需按开始时间升序（[`parse`] 返回的列表已排好序）：二分定位当前时间
/// 之前最后一条字幕，播放页逐帧查找为 O(log n)；重叠字幕显示开始最晚的一条。
#[must_use]
pub fn active(cues: &[Cue], time: f64) -> Option<&str> {
    let index = cues.partition_point(|cue| cue.start <= time);
    let cue = cues.get(index.checked_sub(1)?)?;
    (time < cue.end).then_some(cue.text.as_str())
}

/// 序列化为 SRT：序号、`hh:mm:ss,mmm --> hh:mm:ss,mmm`、文本，条目间空行。
///
/// 跳过空文本条目；负数、NaN、无穷大的时间按 0 输出，毫秒四舍五入。
#[must_use]
pub fn format_srt(cues: &[Cue]) -> String {
    let mut out = String::new();
    let mut index = 1;
    for cue in cues {
        let text = cue.text.trim();
        if text.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&format!(
            "{index}\n{} --> {}\n{text}\n",
            srt_time(cue.start),
            srt_time(cue.end)
        ));
        index += 1;
    }
    out
}

/// 秒转 `hh:mm:ss,mmm`；负数或非有限值归 0。
fn srt_time(seconds: f64) -> String {
    let millis = if seconds.is_finite() && seconds > 0.0 {
        (seconds * 1000.0).round() as u64
    } else {
        0
    };
    let hours = millis / 3_600_000;
    let minutes = millis / 60_000 % 60;
    let secs = millis / 1000 % 60;
    let ms = millis % 1000;
    format!("{hours:02}:{minutes:02}:{secs:02},{ms:03}")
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

/// TTML/DFXP：取 `<p begin end>` 的文本，`<br/>` 换行，忽略样式与嵌套 span 的属性。
fn parse_ttml(content: &str) -> Vec<Cue> {
    use quick_xml::Reader;
    use quick_xml::events::Event;

    let mut reader = Reader::from_str(content);
    let mut cues = Vec::new();
    let mut current: Option<(f64, Option<f64>, String)> = None;
    loop {
        match reader.read_event() {
            Ok(Event::Start(start)) | Ok(Event::Empty(start)) => {
                let name = start.name();
                let local = name.local_name();
                match local.as_ref() {
                    b"p" => {
                        let mut begin = None;
                        let mut end = None;
                        let mut duration = None;
                        for attr in start.attributes().flatten() {
                            let value = attr.unescape_value().unwrap_or_default();
                            match attr.key.local_name().as_ref() {
                                b"begin" => begin = ttml_time(&value),
                                b"end" => end = ttml_time(&value),
                                b"dur" => duration = ttml_time(&value),
                                _ => {}
                            }
                        }
                        if let Some(start) = begin {
                            let end = end.or_else(|| duration.map(|duration| start + duration));
                            current = Some((start, end, String::new()));
                        } else {
                            current = None;
                        }
                    }
                    b"br" if current.is_some() => {
                        if let Some((_, _, text)) = &mut current {
                            text.push('\n');
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(text)) => {
                if let Some((_, _, buffer)) = &mut current {
                    let Ok(text) = text.unescape() else { continue };
                    buffer.push_str(&text);
                }
            }
            Ok(Event::CData(text)) => {
                if let Some((_, _, buffer)) = &mut current {
                    buffer.push_str(&String::from_utf8_lossy(&text));
                }
            }
            Ok(Event::End(end)) if end.name().local_name().as_ref() == b"p" => {
                if let Some((start, end_time, text)) = current.take() {
                    let text = text
                        .lines()
                        .map(str::trim)
                        .collect::<Vec<_>>()
                        .join("\n")
                        .trim()
                        .to_owned();
                    if let Some(end_time) = end_time {
                        cues.push(Cue {
                            start,
                            end: end_time,
                            text,
                        });
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    cues
}

/// TTML 时间：`hh:mm:ss.mmm`、`mm:ss.mmm`、`s.mmm` 或 `1.5s`/`500ms`/`2m`/`1h`。
fn ttml_time(value: &str) -> Option<f64> {
    let value = value.trim();
    if let Some(number) = value.strip_suffix("ms") {
        return number
            .trim()
            .parse::<f64>()
            .ok()
            .map(|number| number / 1000.0);
    }
    for (suffix, scale) in [("h", 3600.0), ("m", 60.0), ("s", 1.0)] {
        if let Some(number) = value.strip_suffix(suffix) {
            return number
                .trim()
                .parse::<f64>()
                .ok()
                .map(|number| number * scale);
        }
    }
    let parts: Vec<&str> = value.split(':').collect();
    let (hours, minutes, seconds) = match parts.as_slice() {
        [minutes, seconds] => (
            0.0,
            minutes.parse::<f64>().ok()?,
            seconds.parse::<f64>().ok()?,
        ),
        [hours, minutes, seconds] => (
            hours.parse::<f64>().ok()?,
            minutes.parse::<f64>().ok()?,
            seconds.parse::<f64>().ok()?,
        ),
        _ => return None,
    };
    Some(hours * 3600.0 + minutes * 60.0 + seconds)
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
        // 字幕间隙与时间边界（区间左闭右开、按开始时间二分定位）。
        assert_eq!(active(&cues, 0.0), None);
        assert_eq!(active(&cues, 1.0), None);
        assert_eq!(active(&cues, 1.5), Some("第一句"));
        assert_eq!(active(&cues, 4.5), Some("第二句\n第二行"));
        assert_eq!(active(&cues, 99.0), None);
        assert_eq!(active(&cues, f64::NAN), None);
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

    #[test]
    fn srt_formats_and_round_trips() {
        let cues = vec![
            Cue {
                start: 1.5,
                end: 3.0,
                text: "第一句".to_owned(),
            },
            Cue {
                start: 3661.25,
                end: 3724.0,
                text: "第二句\n第二行".to_owned(),
            },
            Cue {
                start: 4.0,
                end: 5.0,
                text: "   ".to_owned(),
            },
        ];
        let srt = format_srt(&cues);
        assert_eq!(
            srt,
            "1\n00:00:01,500 --> 00:00:03,000\n第一句\n\n2\n01:01:01,250 --> 01:02:04,000\n第二句\n第二行\n"
        );
        let parsed = parse(&srt, Format::Srt).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0], cues[0]);
        assert_eq!(parsed[1], cues[1]);
        assert_eq!(format_srt(&[]), "");
    }

    #[test]
    fn srt_time_clamps_invalid_values() {
        assert_eq!(srt_time(-1.0), "00:00:00,000");
        assert_eq!(srt_time(f64::NAN), "00:00:00,000");
        assert_eq!(srt_time(f64::INFINITY), "00:00:00,000");
        assert_eq!(srt_time(59.9995), "00:01:00,000");
        assert_eq!(srt_time(359_999.999), "99:59:59,999");
        assert_eq!(srt_time(359_999.999_6), "100:00:00,000");
    }

    #[test]
    fn parses_ttml_with_breaks_and_offsets() {
        let ttml = r#"<?xml version="1.0"?>
<tt xmlns="http://www.w3.org/ns/ttml"><body><div>
<p begin="00:00:01.500" end="00:00:03.000">你好<br/>world</p>
<p begin="4s" dur="1500ms"><span>第二句</span></p>
</div></body></tt>"#;
        let cues = parse(ttml, Format::Ttml).unwrap();
        assert_eq!(cues.len(), 2);
        assert_eq!((cues[0].start, cues[0].end), (1.5, 3.0));
        assert_eq!(cues[0].text, "你好\nworld");
        assert_eq!((cues[1].start, cues[1].end), (4.0, 5.5));
        assert_eq!(cues[1].text, "第二句");
        assert_eq!(Format::detect("a.ttml"), Some(Format::Ttml));
        assert_eq!(Format::detect("a.dfxp"), Some(Format::Ttml));
        assert_eq!(ttml_time("01:02:03.250"), Some(3723.25));
        assert_eq!(ttml_time("2m"), Some(120.0));
        assert_eq!(ttml_time("bogus"), None);
    }
}
