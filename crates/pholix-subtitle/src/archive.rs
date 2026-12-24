//! 字幕 zip 包：解压包内全部文本轨，按格式优先级与大小排序。
//!
//! TV 把整包解压后让用户逐条选；`extract_all` 返回全部条目，`extract` 取排序第一条
//! （优先 SRT，其次 ASS/VTT/TTML，同格式取最大）。解压上限对齐 TV `SubtitleArchive`
//! （256 项、128 MiB）。

use std::io::{Cursor, Read};

use crate::Format;

/// 单条压缩包字幕上限；超过视为错误包。
const MAX_TOTAL_BYTES: u64 = 128 * 1024 * 1024;
/// 条目数上限，防止超多小文件拖慢解压。
const MAX_ENTRIES: usize = 256;

/// 压缩包里挑出的字幕。
#[derive(Debug, Clone, PartialEq)]
pub struct Extracted {
    /// 包内文件名（含扩展名）。
    pub name: String,
    /// 文本格式。
    pub format: Format,
    /// 已按 BOM/UTF-8/GBK 解码的文本。
    pub text: String,
}

/// 从 zip 包取一条字幕；优先 `.srt`，其次 `.ass`，再 `.vtt`，同格式取最大文件。
///
/// # Errors
/// 包损坏、超过条目/解压上限、或没有受支持的文本轨。
pub fn extract(bytes: &[u8]) -> Result<Extracted, crate::SubtitleError> {
    extract_all(bytes)?
        .into_iter()
        .next()
        .ok_or_else(|| crate::SubtitleError::new("压缩包里没有受支持的字幕"))
}

/// 解压 zip 包里的全部受支持文本轨，按格式优先级（SRT→ASS→VTT→TTML）、
/// 同格式大小降序、文件名排序；空文本与 `__MACOSX/` 元数据会被跳过。
///
/// # Errors
/// 包损坏、超过条目/解压上限、或没有受支持的文本轨。
pub fn extract_all(bytes: &[u8]) -> Result<Vec<Extracted>, crate::SubtitleError> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|error| format!("字幕压缩包损坏：{error}"))?;
    if archive.len() > MAX_ENTRIES {
        return Err(crate::SubtitleError::new(format!(
            "字幕压缩包条目过多：{}",
            archive.len()
        )));
    }
    let mut found: Vec<(u8, u64, String, Extracted)> = Vec::new();
    let mut total = 0_u64;
    for index in 0..archive.len() {
        let mut file = archive
            .by_index(index)
            .map_err(|error| format!("读取字幕压缩包失败：{error}"))?;
        if file.is_dir() {
            continue;
        }
        let Ok(raw_name) = file.name() else {
            continue;
        };
        let Ok(rank) = rank(&raw_name) else {
            continue;
        };
        let name = archive_name(&raw_name);
        let size = file.size();
        total = total.saturating_add(size);
        if total > MAX_TOTAL_BYTES {
            return Err(crate::SubtitleError::new("字幕压缩包解压后过大"));
        }
        let mut raw = Vec::with_capacity(usize::try_from(size).unwrap_or(0));
        file.read_to_end(&mut raw)
            .map_err(|error| format!("解压字幕失败：{error}"))?;
        let format = Format::detect(&name).ok_or_else(|| "unsupported subtitle".to_owned())?;
        let text = decode(&raw);
        if text.trim().is_empty() {
            continue;
        }
        found.push((rank, size, name.clone(), Extracted { name, format, text }));
    }
    if found.is_empty() {
        return Err(crate::SubtitleError::new("压缩包里没有受支持的字幕"));
    }
    found.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.2.to_lowercase().cmp(&b.2.to_lowercase()))
            .then_with(|| a.2.cmp(&b.2))
    });
    Ok(found.into_iter().map(|(_, _, _, item)| item).collect())
}

/// 格式优先级：数字越小越优先。
fn rank(name: &str) -> Result<u8, ()> {
    let lower = name.to_ascii_lowercase();
    if lower.contains("__macosx/") {
        return Err(());
    }
    let Some(format) = Format::detect(&lower) else {
        return Err(());
    };
    Ok(match format {
        Format::Srt => 0,
        Format::Ass => 1,
        Format::Vtt => 2,
        Format::Ttml => 3,
    })
}

fn archive_name(name: &str) -> String {
    name.rsplit('/').next().unwrap_or(name).to_owned()
}

/// 按 BOM、UTF-8、GBK 顺序解码字幕字节；换行统一为 `\n`。
#[must_use]
pub fn decode(bytes: &[u8]) -> String {
    let text = if let Some(rest) = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        String::from_utf8_lossy(rest).into_owned()
    } else if let Some(rest) = bytes.strip_prefix(&[0xff, 0xfe]) {
        utf16(rest, true)
    } else if let Some(rest) = bytes.strip_prefix(&[0xfe, 0xff]) {
        utf16(rest, false)
    } else if let Ok(text) = std::str::from_utf8(bytes) {
        text.to_owned()
    } else {
        let (text, _, _) = encoding_rs::GBK.decode(bytes);
        text.into_owned()
    };
    text.replace("\r\n", "\n").replace('\r', "\n")
}

fn utf16(bytes: &[u8], little: bool) -> String {
    let units = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            if little {
                u16::from_le_bytes([pair[0], pair[1]])
            } else {
                u16::from_be_bytes([pair[0], pair[1]])
            }
        })
        .collect::<Vec<_>>();
    String::from_utf16_lossy(&units)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;
    use std::io::Write;

    fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buffer = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut buffer);
            for (name, body) in entries {
                writer
                    .start_file(name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                writer.write_all(body).unwrap();
            }
            writer.finish().unwrap();
        }
        buffer.into_inner()
    }

    #[test]
    fn picks_the_largest_srt_and_skips_macos_metadata() {
        let bytes = zip(&[
            ("__MACOSX/._a.srt", b"junk"),
            ("small.srt", b"1\n00:00:01,000 --> 00:00:02,000\nA\n"),
            (
                "large.srt",
                b"1\n00:00:01,000 --> 00:00:02,000\n\xe4\xb8\xad\xe6\x96\x87\n",
            ),
            ("other.ass", b"[Script Info]\n"),
        ]);
        let item = extract(&bytes).unwrap();
        assert_eq!(item.name, "large.srt");
        assert_eq!(item.format, Format::Srt);
        assert!(item.text.contains("中文"));
    }

    #[test]
    fn decodes_gbk_when_utf8_is_invalid() {
        let body = b"1\n00:00:01,000 --> 00:00:02,000\n\xd6\xd0\xce\xc4\n";
        let item = extract(&zip(&[("gbk.srt", body)])).unwrap();
        assert!(item.text.contains("中文"));
    }

    #[test]
    fn extract_all_returns_every_track_sorted_by_format_then_size() {
        let bytes = zip(&[
            ("__MACOSX/._a.srt", b"junk"),
            ("small.srt", b"1\n00:00:01,000 --> 00:00:02,000\nA\n"),
            (
                "large.srt",
                b"1\n00:00:01,000 --> 00:00:02,000\n\xe4\xb8\xad\xe6\x96\x87\n",
            ),
            ("other.ass", b"[Script Info]\n"),
            ("empty.vtt", b"   \n"),
        ]);
        let items = extract_all(&bytes).unwrap();
        let names: Vec<&str> = items.iter().map(|item| item.name.as_str()).collect();
        assert_eq!(names, ["large.srt", "small.srt", "other.ass"]);
        assert_eq!(extract(&bytes).unwrap().name, "large.srt");
    }

    #[test]
    fn rejects_a_package_without_subtitles() {
        let bytes = zip(&[("readme.txt", b"nothing")]);
        assert!(extract(&bytes).is_err());
    }
}
