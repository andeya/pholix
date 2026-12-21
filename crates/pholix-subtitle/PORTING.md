# pholix-subtitle 移植说明

## 来源

| TV 文件 | Rust | 状态 |
| --- | --- | --- |
| `player/subtitle/SubtitleFileContent.java` | `Format::detect` + `parse`（由 `catalog::fetch_text` 取内容） | 部分 |
| media3 `SubtitleParser`（SRT/VTT/ASS 文本） | `parse_srt` / `parse_vtt` / `parse_ass` / `active` | 完成 |

## 行为清单

1. SRT：`hh:mm:ss,mmm --> hh:mm:ss,mmm`，允许逗号/点作为毫秒分隔；多行文本用 `\n` 拼接。
2. VTT：跳过 `WEBVTT` 头；时间戳可省略小时（`mm:ss.mmm`），`-->` 后的设置字段忽略。
3. ASS/SSA：只取 `Dialogue:`，字段前 9 个按逗号切分，第 10 个字段起为文本；去掉 `{...}` 样式块，`\N`/`\n` 转换行、`\h` 转空格。
4. 丢弃 `end <= start` 或文本为空的条目，结果按开始时间稳定排序。
5. `active(cues, t)` 命中 `[start, end)` 的第一条。
6. 播放器只取播放载荷 `subs` 中第一条 http(s) 且扩展名/`format` 可识别的字幕；`V` 切换显示。

## 未移植

- 字幕翻译/AI 转写（`SubtitleTranslation*`、`Speech*`、`GeminiAudioTranscription` 等）与 OCR（`BitmapSubtitleOcr`）。
- 下载、导出到 Downloads（`SubtitleExport`）、外部字体（`ExternalFont`）。
- 播放器内嵌字幕轨（非文本文件）依赖 Rune 媒体后端，尚无接口。
