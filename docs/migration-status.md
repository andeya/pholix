# TV → Pholix 移植进度报告

> 架构与分层以 `docs/architecture.md` 为准；本文只登记状态与缺口。

> 证据口径：TV `9dfad5808`（Bump app version to 5.9.8），Pholix `b1605d6`，2026-12-25 实测。
> 架构与分层见 `docs/architecture.md`；体积/性能见 `docs/size-budget.md`。
> 行数均为 `*.java` / `*.rs` 源文件行数，不含测试与生成物。

## 结论

按代码量算移植约 70%，按功能清单算约 95%；在真实设备上验证过的部分明显偏低。

剩余缺口集中在三块：

1. 音频翻译/语音转写：**分窗、PCM 源、OpenAI 实时协议、播放页接线已落地**（真机手测待做）
   （`pholix-audio::{vad,windows,caption,realtime}`、`pholix-decode`、`src/speech.rs`）；
   剩 UI 接线（送流/出字幕/自解码出声）与 Gemini/Doubao/自定义三家。
2. Android/iOS 系统级集成：逐项登记在 `docs/platform-matrix.md`（上游阻塞 / 需平台胶水，
   各带降级路径）。
3. 195 条任务中有 55 条“代码完成但没有真机或端到端验证”。

技术方案见 `docs/gaps-plan.md`。

`rust-anything map ../TV` 报 0/48 有 Rust 移植，不代表进度为零：它只识别自己 `bridge` 生成的录制，本项目按 `AGENTS.md` §6.2 手写移植。本报告改用源码规模和功能清单对照。

## 量化基线

| | TV（Java） | Pholix（Rust） |
| --- | --- | --- |
| 代码行数 | 116,526 | 82,153 |
| 测试 | 0 | 801 个 `#[test]` |
| 模块 | 15 个包 | 22 个 crate + 9 个 feature |

行数不能直接相除。Pholix 不包含三类代码，它们由 Rune 运行时替代：Android 生命周期胶水、`ui/dialog` 与 `ui/custom`（合计 14,204 行）、ExoPlayer/mpv 两套引擎内核（3,336 行）。

## 按模块对照

| TV 模块 | 行数 | Pholix 状态 | 判定 |
| --- | --- | --- | --- |
| `bean` 数据模型 | 7,440 | `pholix-core::model` 等 19 个类型 | 完成 |
| `api` 配置/解析器 | 5,379 | `pholix-core::config`、`pholix-live`、`pholix-danmaku` | 完成 |
| `server` 网页遥控/上传/插件调试 | 3,811 | `pholix-server` 8,205 行、`pholix-remote` 3,960 行 | 完成，另有配对、WebSocket、截图 |
| `setting` | 3,544 | `features/settings` 4,240 行 | 完成 |
| `playback` 播放策略 | 3,179 | `pholix-playback`：历史、跳过、回退、预取 | 完成 |
| `browse` 浏览树 | 1,078 | `pholix-core::browse` | 完成 |
| `dlna` 投屏 | 443 | `pholix-dlna`，发送端与接收端 | 完成 |
| `db` 存储 | 488 | `pholix-store`，对齐 Room v36 | 完成 |
| `quickjs` JS 运行时 | 2,664 | `pholix-js` | 完成 |
| `nodejs` Node 运行时 | 2,543 | `pholix-node` 118 行 | 部分：缺 `fs`、`zlib`、`stream`、`child_process` |
| `chaquo` Python 运行时 | 1,100 | `pholix-py` | 部分：宿主只有 `http_get`、`log` 和两个 base64 函数 |
| `thunder`、`tvbus`、`hook` | 2,091 | 只解析直链，其余交给外部应用 | 最终态：闭源 `.so`/`.aar`，没有 Rust 实现路径 |
| `player/audio` 音频翻译 | 2,342 | `pholix-audio::{realtime,vad,windows,caption}` + `pholix-decode` + `src/speech.rs` + `src/app/voice_subtitle.rs` | OpenAI 实时协议 + PCM 源 + 分窗/字幕累积 + 播放页入口与面板（译文覆盖字幕层）完成；另三家提供方（Gemini/Doubao/Cloudflare 定时窗口）仍在 `docs/gaps-plan.md` §1 |
| `player/subtitle` 中的语音类 | 约 1,500 | 无（文字翻译部分已完成） | 未开始 |
| `service`（`PlaybackService` 等） | 1,958 | 无 | 未开始 |
| `newpipe` YouTube | 457 | `pholix-youtube`：SABR 协议、传输、解码 | 代码完成，未用真实 YouTube 响应验证 |
| `player/exo`、`player/mpv` 引擎内核 | 3,336 | 由 Rune `Player` 替代 | 不移植，代价见“结构性风险”第 2 条 |
| `ui/dialog`、`ui/custom` | 14,204 | 插件对话框已完整，其余由 rune-kit 组件替代 | 部分 |

`player/audio` 的 2,342 行指 `AudioTranslationService`、`RealtimeAudioTranslation` 及 OpenAI/Gemini/Doubao/Custom 四个实现。`player/subtitle` 的约 1,500 行是估算，对应 `AudioTranscription`、`SpeechDetector`、`AudioWindows` 等文件，这部分没有逐文件计数。

## 验证状态

`docs/progress.md` 共 195 条任务。

| 状态 | 数量 |
| --- | --- |
| 阻塞 | 2 |
| 完成，但没有真机或端到端验证 | 55 |
| 完成但平台受限 | 3 |

两条阻塞：

- 桌面 GPU 媒体出画：本机 macOS 12 低于 Rune Metal 要求的 macOS 13。
- iOS 媒体出画：模拟器缺少 `MTLSimSharedEvent` 的等待接口，只能真机验证。

55 条“未验证”的判定依据是备注中带有“无真机 E2E”“桌面单测”“纯逻辑”“未录制”“无宿主调用方”等字样。其中包含确实只有纯逻辑的任务，所以这个数字是上限，不等于 55 个功能都不可用。

已在设备上跑通的链路：

- Android 模拟器：首页到分类、列表、详情、直播、播放；JS 插件；插件对话框；投屏页。
- iOS 模拟器：JS 插件全链路；AVFoundation 解码。
- Chrome：首屏。
- macOS：headless 渲染。

没有在设备上验证的代表性项：DLNA 与真实电视的互操作、网页遥控的配对/截图/WebSocket、字幕在线搜索的多数站点、12 家翻译服务、更新器安装、分享与深链、Android APK 安装。

## 当前门禁

本次实测结果：

- `cargo fmt --all --check` 通过。
- `scripts/arch-check.sh` 通过（33 crates）。
- 生产代码中没有 `todo!` 或 `unimplemented!`。

`dist/` 下只有 Android 的 3 个 APK，`dist/web` 与 `dist/ios` 没有产物。

## 结构性风险

### 1. `src/app.rs` 过大

`src/app.rs` 有 21,650 行，占全部代码的 26%。方案要求根包只做装配，现状是历史、收藏、EPG、投屏、对话框、更新等状态机都在这个文件里。

### 2. 平台引擎缺口被“降级为提示”

以下能力没有实现，当前 pin 的 Rune 也不提供对应接口：

- 多音轨切换
- DRM
- 系统媒体会话（通知栏、锁屏控制）
- 后台播放
- Android Auto

TV 的典型场景（电视大屏、后台听）在 Pholix 上目前不成立。

### 3. 未验证任务累积成回归面

没有真机或浏览器自动化，这些功能的实际可用性未知，后续改动也无法发现它们是否被破坏。
