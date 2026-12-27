# rune-media-av（vendored 补丁）

上游 `rune-media-av`（Rune workspace，pin `7e9ef86fe9e5f1cef7d15586f9e705926727d1e6`）的 macOS 播放路径
在起播前用同步 `AVURLAsset.tracksWithMediaType:` 校验轨道（`src/video/macos/asset.rs::meta`）。
macOS 13 对这个 API 的 HLS（`.m3u8`）流返回 0 条轨道——即使 `AVPlayer` 本身能正常 `readyToPlay`
（实测 ffzy 采集站 m3u8 与 Apple 官方 HLS 示例一致；远程 MP4 同步能查到 audio=1 / video=1）。
于是 Rune 报 `no playable audio track (unreachable, or a format AVFoundation can't read)`，
macOS 上所有 HLS 内容都播不了；社区采集站的流几乎全是 HLS。上游最新 rev 仍未处理（HLS 支持只有
Android 的 `video/android/hls.rs`；Windows 明确不支持 HLS）。

## 改动（其余源码与上游 rev 7e9ef86 一致）

- `src/video/macos/asset.rs`：新增 `is_hls_source()`；`open()` 在源是 `.m3u8` 且 `meta()` 失败时
  不再报错，返回「轨道信息未知」的 `Meta`（duration 取 `asset.duration()`，size/frame 为 `None`，
  audio 路径 `sound = true`），交给 `AVPlayer` 自己校验与出画。
- `src/video/macos/posters.rs`：HLS 取不到同步海报帧时返回空帧，不让整条 clip 因海报失败。
- `src/video/text_track/mod.rs`：给一组重导出加 `#[allow(unused_imports)]`（某些特性组合未用到）。
- `src/lib.rs`：crate 级 `#![allow(warnings)]`，作为依赖编译时不把上游 lint 带进本仓库门禁。

## 验证与限制

- 已验证：macOS 13.7.8 / Intel（Rune 自动 CPU 路径走 `Player::audio()`）：嗅探出的
  `setup.ffzy-ting.com/.../index.m3u8` 能起播并推进进度（`first_play_ms` 落盘）。
- 未验证：GPU 视频路径（`Kind::Video`）。`AVAssetImageGenerator` 对 HLS 的缩略图与本补丁的
  `has_sound`（仍为 false）只在 Apple Silicon / `RUNE_CPU_FIRST=gpu` 上才会走到，需要在真机复核。

## 何时删除

上游在 macOS 处理 HLS（不再用同步轨道枚举否决播放）后，删除本目录与根 `Cargo.toml` 的
`[patch."https://github.com/anomalyco/rune"]` 里对应条目，并把 vendor 的其它 crate（rune-staging）
同步到新 rev。
