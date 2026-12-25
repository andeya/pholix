# 平台能力矩阵（缺口登记）

> 架构与分层以 `docs/architecture.md` 为准；本文只登记状态与缺口。

> 用途：把"没有实现"变成可检查的承诺。每格写清 **现状 / 原因 / 降级 / 依赖**。
> 依据：Rune pin `12d3a1cf` 源码实测 + `AGENTS.md` §1（禁止自写平台语言胶水）。
> 更新时机：任何一格状态变化时同步本表。

## 系统级能力

| 能力 | 现状 | 原因 | 降级 | 解除依赖 |
|---|---|---|---|---|
| iOS 后台音频 | 前台可出声，退后台被挂起 | Rune 已激活 `AVAudioSessionCategoryPlayback`，但 `UIBackgroundModes: audio` 在**上游 iOS 宿主模板**里；`packaging/ios/Info.plist` 是项目自有文件，`rune-pkg` 未消费它 | 前台播放 | 上游提供 plist 注入或 rune-pkg 支持模板覆盖 |
| Android 后台播放 | 不支持 | 需要前台 `Service`（`foregroundServiceType=mediaPlayback`）+ 清单声明 + Java/Kotlin 类；按 §1 不得自写平台胶水 | 前台播放（锁屏后音频中断） | Rune 提供 Service 宿主 API |
| 媒体会话（通知栏/锁屏） | 不支持 | `MediaSession.setCallback` 需要 `MediaSession.Callback` 的 Java 子类；JNI 无法凭空创建类 | 应用内控件 | 上游提供带回调的会话宿主 |
| Android Auto / Car App | 不支持 | 需 Car App Service + 清单声明（同上，平台胶水） | 手机/平板直连 | 上游 |
| 多音轨切换（`AVMediaSelectionGroup` / `TrackSelectionOverride`） | 不支持 | Rune `Player` 未暴露音轨枚举与选择 | 使用默认音轨；文档记"多音轨不可用" | 上游 |
| DRM（Widevine/PlayReady） | 不支持 | 需商业 SDK 与平台集成 | 只播无 DRM 内容 | 上游 / 商业授权 |
| 自解码 PCM 抽样（音效、实时语音） | 解码已就绪，未接入播放页 | `crates/pholix-decode`（AAC/ISO-MP4、HLS 列表）+ `src/speech.rs`（地址 → 16 kHz 单声道 → 分窗），回环站点测试覆盖；`PcmPlayer` 未接入播放页 | 平台解码无音效 | 播放页接入自解码（静音平台播放、`PcmPlayer` 出声），见 `docs/gaps-plan.md` §1 |
| 解码器覆盖 | **AAC（ISO-MP4 / 裸 ADTS）+ MP3 + MPEG-TS 解复用** | ADTS 读取器随 symphonia `aac` 特性注册；`pholix-decode::ts` 自带 PAT/PMT/PES 解复用；MPEG-2 ADTS（Apple 编码器）按 ID 位规范成 MPEG-4；MP3 解码器随 `mp3` 特性注册但**无素材**因而未验证解码 | AC-3/E-AC-3、H.265 视频、DRM 不在范围（上游无解码器） | 新增格式同步本行并在测试里加素材 |

## 插件运行时

| 运行时 | Android/iOS/桌面 | Web | 现状 |
|---|---|---|---|
| JS 插件 | `rquickjs` + `pholix-js` | 同（Worker） | 完整 |
| Node 插件 | `node:` 子集：`path`/`querystring`/`events`/`buffer`/`crypto`/`url`/`http(s)`/`fs`（含写入）/`zlib` | 同 | `stream`/`child_process`/`worker_threads` **明确不提供** |
| Python 插件 | `rustpython-vm` + `pholix_host`（`http_get`/`http_post`/`b64_encode`/`b64_decode`/`log`） | 不支持 | 生态受限：仅白名单函数，无 `requests`/`numpy` |
| Jar 插件 | `pholix-jar` 只枚举类名，运行时提示"需 JVM/Dalvik" | 不支持 | 不移植（TV 侧也依赖外部 Dalvik） |

## 媒体引擎

| 平台 | 出画 | 备注 |
|---|---|---|
| Android | 模拟器实跑通过（SwiftShader Vulkan） | 需 `RUNE_GPU_BACKEND`/模拟器 GPU 模式为 swiftshader |
| iOS | 模拟器实跑通过（AVFoundation 解码） | 多音轨/DRM 受上表限制 |
| macOS | 12.6 实机首屏通过；GPU 出画需 macOS 13+ | Rune Metal 后端要求 macOS 13 |
| Web | 构建通过，首屏在 Chrome 验证；`cargo check`/`clippy --target wasm32-unknown-unknown` 全绿 | — |
| Windows / Linux | **未构建、未验证** | 需在对应机器上跑 `scripts/rune-pkg.sh` |

## 打包产物

| 平台 | 产物 | 验证 |
|---|---|---|
| Android | `dist/android/*.apk`（arm64-v8a / armeabi-v7a / x86_64） | 模拟器安装 + 启动 + 首屏 |
| iOS | `dist/ios/Pholix-ios.zip`、`Pholix.xcframework` | 模拟器安装 + 首屏 |
| macOS | `dist/mac/Pholix.app`（`LSMinimumSystemVersion=12.0`） | 12.6 实机启动 |
| Web | `dist/web/index.html` + `manifest.json` | Chrome 首屏 |
| Windows / Linux | 无 | 见上 |

## 维护规则

1. 新增平台能力前，先在本表登记「现状 / 原因 / 降级 / 依赖」，再动代码。
2. 任何"上游阻塞"项，若上游出现接口，须在同一 PR 里移除降级路径并更新本表。
3. 本表与 `docs/migration-status.md`、`docs/gaps-plan.md` 同步更新。
