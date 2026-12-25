# 三块硬缺口：技术方案

> 架构与分层以 `docs/architecture.md` 为准；本文只登记状态与缺口。

> 口径：`docs/migration-status.md` 的三块缺口（音频翻译、系统级集成、Node/Python 子集）。
> 约束：`AGENTS.md` §1（100% Rust，禁止自写平台语言胶水）、§2（Rune 优先，先核对 pin 的
> `12d3a1cf` 源码）、§5（七平台一等）。
> 每项都给出「能做什么 / 卡在哪 / 降级路径」，避免「看着像缺口、其实上游不给接口」。

## 1. 音频翻译与实时语音转写（TV 约 3 800 行）

### TV 实现事实（`/src/TV` 实测）

| 文件 | 行 | 作用 |
|---|---|---|
| `player/audio/AudioTranslationService.java` | 164 | 服务枚举、能力矩阵（可预取/可实时）、路由推导 |
| `player/audio/RealtimeAudioTranslation.java` | 794 | 实时流协议（OpenAI / Gemini / Doubao / 自定义） |
| `player/audio/AudioSubtitleTranslation.java` | 349 | 把转写结果接成字幕轨 |
| `player/audio/AudioCaptionBuffer.java` | 231 | 字幕累积与落地 |
| `player/subtitle/SpeechAudioWindows.java` | — | PCM 分窗与切点（依赖 `TeeAudioProcessor` 取 ExoPlayer PCM） |
| `player/subtitle/SpeechDetector.java` | 39 | Silero VAD（`RuntimeModule.SILERO`，ONNX） |
| `player/audio/{OpenAi,Gemini,Doubao,Custom}` | 503 | 四家提供方 |

关键前置：TV 通过 `TeeAudioProcessor.AudioBufferSink` 拿到**解码后的 PCM**（16 kHz 单声道 i16）。

### Pholix 现状与卡点

- `rune::Player`（平台解码）**不暴露 PCM 抽样点**：`src/app/actions.rs` 的
  `audio_pcm_available()` 恒为 `false`，音效面板因此禁用。
- 可用的 PCM 只有**自解码路径**：`pholix-platform/src/audio.rs` 的
  `AudioOutputSpec::on_render` 拉模式 + `pholix_audio::EqChain`。
- **P0 已落地（本次）**：`crates/pholix-decode` 负责「容器/码流 → PCM」
  （symphonia AAC + ISO-MP4；`Pcm`/`Pcm.duration_ms`、错误类型 `DecodeError`），
  `src/speech.rs` 负责「播放地址 → 语音段」：解析直连音频或 HLS 主/媒体列表
  （`EXT-X-MEDIA TYPE=AUDIO` 优先 `DEFAULT=YES`）、取数、解码、折算 16 kHz 单声道、
  过 `pholix_audio::windows`。回环站点测试覆盖直连、主列表展开、媒体列表直用、
  404、加密列表、请求头透传。
- **解码覆盖已与 TV 对齐**（本轮补齐）：裸 ADTS（含 Apple 的 MPEG-2 ADTS，按 ID 位规范成
  MPEG-4）、MP3（symphonia `mp3` 特性）、MPEG-TS 解复用（`pholix-decode::ts` 自带
  PAT/PMT/PES）。`decode_media` 按字节分流 TS / 裸 ADTS / 普通容器。
- **仍缺**：AC-3 与 DRM（上游无解码器）；把 PCM 送进设备播放（`PcmPlayer` 已有，
  未接入播放页）；转写客户端另三家提供方。

### 方案（三步，均纯 Rust）

1. **可插拔分窗（本次实现）**：`pholix-audio::vad` + `pholix-audio::windows`
   - 输入：单声道 16 kHz i16，512 样本/帧（32 ms），逐帧 `Scorer` 给出语音概率。
   - 切点沿用 TV 常量：语音起点 0.5、静音终点 0.35 且连续 13 帧、尾部保护 1 600 ms。
   - 输出：`SpeechWindow { start_ms, end_ms, pcm }`，以及与 TV 一致的「静音间隙」标记。
   - `Scorer` 默认实现为能量 VAD（零依赖、可测）；模型版（Silero ONNX）作为
     第二实现，后续用 `tract`（纯 Rust ONNX）加载，模型文件按需下载，不进仓库。
2. **转写/翻译客户端**：`pholix-audio::realtime`（协议编解码 + 长连接会话）
   - 已落地 **OpenAI 实时翻译**一种：`session.update` / `session.input_audio_buffer.append`
     / `session.close` 报文与 `session.updated` / `delta` / `error` / `session.closed`
     事件（形状取自 TV `OpenAiAudioTranslation.java`），`Session::{open,send_audio,finish,next_event}`；
     `error.code` 折算为 `Limit`（额度/频率）与 `Access`（key/权限）。
   - 传输由 `pholix-net::ws::WsSession` 提供（带 `WsError` 类型化错误与读超时）。
   - 待补：Gemini / Doubao / 自定义三家（同一接口后追加）；`Config` 的 key 取自
     `pholix-core::config` 的 `translation.audio.providers`。
3. **字幕落地**：`pholix-audio::caption` 把转写片段拼成带时间的 `Cue`，接到现有
   `sub_tracks` 作为「实时轨道」，不写历史、不落盘。

### 本次执行范围与验收

- 落地第 1 步与第 3 步（分窗 + 字幕累积），带单元测试：静音不出窗、语音出窗边界、
  尾部保护、字幕合并与时间对齐。
- 第 2 步（网络协议）**OpenAI 一家已落地**（见上），其余三家待补；
  UI 接线（送 24 kHz 帧、把 `Delta` 拼成实时字幕轨）尚未开始。
- 前置依赖（PCM 源）**已完成**：`crates/pholix-decode` + `src/speech.rs`（见上「P0 已落地」）；
  第 2 步因此不再被 PCM 源阻塞，只等协议客户端与 UI 接入。

## 2. 系统级集成（后台播放、媒体会话、Android Auto、多音轨、DRM）

### 逐项判定（Rune `12d3a1cf` 实测）

| 能力 | Rune | 纯 Rust 可行路径 | 结论 |
|---|---|---|---|
| iOS 后台音频 | 已激活 `AVAudioSessionCategoryPlayback` | 需 `UIBackgroundModes: audio` | **卡在打包模板**：`packaging/ios/Info.plist` 是我们的，但 `rune-pkg` 的 iOS 宿主模板来自上游，未消费该文件；需上游/rune-pkg 支持 |
| Android 后台播放 | 无 | 需前台 `Service`（`mediaPlayback` 类型） | **需平台胶水**（Service 类 + Manifest），按 §1 禁止 |
| 媒体会话（通知栏/锁屏） | 无 | `android.media.session.MediaSession` 可经 `jni` 调用；但传输键回调需要 `MediaSession.Callback` 子类 | **状态可播报，控制键不可**：只能上报 `PlaybackState`/`Metadata`，回调需 Java 类 |
| Android Auto | 无 | 需 Car App Service + 清单声明 | **需平台胶水** |
| 多音轨切换 | 无 | 需 `AVMediaSelectionGroup` / `TrackSelectionOverride` 等宿主接口 | **上游阻塞** |
| DRM | 无 | 需 Widevine/PlayReady SDK | **上游阻塞** |

### 结论与降级路径

- 本次只做**能力矩阵落地**（`docs/platform-matrix.md`）：每格写「现状 / 原因 / 降级 / 上游依赖」，
  让"没有实现"变成可检查的承诺，而不是口头缺口。
- 状态播报（Android `MediaSession` 的 `PlaybackState`/`Metadata`）可作为下一步：不依赖 Java 类，
  但收益有限（无控制键），优先级低于缺口 1/3。
- 明确降级：电视大屏场景由"应用在前台播放"覆盖；后台听需等上游提供前台服务宿主接口。

## 3. Node / Python 运行时子集

### TV 事实

- TV 直接捆绑完整 Node 与 Chaquo Python：内置模块天然齐全。
- Pholix 用 `rquickjs`（Node 侧是 `node:` 内置模块子集，纯 JS + Rust 原生函数）与
  `rustpython-vm`（Python 侧）。

### 方案（按插件实际用法补齐，不做"全量 Node"）

1. `node:fs` 增加写入族（`writeFileSync`/`appendFileSync`/`mkdirSync`/`existsSync`/
   `unlinkSync`/`readdirSync`），根目录沿用既有沙箱（应用数据目录）。
2. `node:zlib` 已完成（`deflateSync/inflateSync/gzipSync/gunzipSync`）。
3. Python 宿主补齐 `base.spider` 常用面：`http_post`、`json`（内置）、`re`（内置）、
   `base64`（已有 b64encode/b64decode）、`time`（内置）。
4. 明确不做：`child_process`、`stream`、`worker_threads`（安全与体积代价大于收益），
   在文档里记为"插件不支持"。

### 本次执行范围与验收

- `node:fs` 写入族 + `pholix-py` 的 `http_post`，各带测试（真实临时目录 / 回环 HTTP）。

## 执行顺序

1. 缺口 1 第 1、3 步（分窗 + 字幕）——纯逻辑，可单测。
2. 缺口 3（fs 写 + py http_post）——纯逻辑 + 本地 IO，可单测。
3. 缺口 2：`docs/platform-matrix.md` 能力矩阵。
