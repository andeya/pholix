# 三块硬缺口：技术方案

> 架构与分层以 `docs/architecture.md` 为准；本文只登记状态与缺口。

> 约束：`AGENTS.md` §1（100% Rust，禁止自写平台语言胶水）、§2（Rune 优先，先核对 `Cargo.toml`
> 当前 pin 的 Rune 源码）、§5（七平台一等）。
> 每项都给出「能做什么 / 卡在哪 / 降级路径」，避免「看着像缺口、其实上游不给接口」。

## 1. 音频翻译与实时语音转写

### 现状与卡点

- `rune::Player`（平台解码）**不暴露 PCM 抽样点**：`src/app/actions.rs` 的
  `audio_pcm_available()` 恒为 `false`，音效面板因此禁用。
- 可用的 PCM 只有**自解码路径**：`pholix-platform/src/audio.rs` 的
  `AudioOutputSpec::on_render` 拉模式 + `pholix_audio::EqChain`。
- `crates/pholix-decode` 负责「容器/码流 → PCM」（symphonia AAC + ISO-MP4、裸 ADTS、MP3、
  MPEG-TS 解复用），`src/speech.rs` 负责「播放地址 → 语音段」：解析直连音频或 HLS 主/媒体列表
  （`EXT-X-MEDIA TYPE=AUDIO` 优先 `DEFAULT=YES`）、取数、解码、折算 16 kHz 单声道、过
  `pholix_audio::windows`。回环站点测试覆盖直连、主列表展开、媒体列表直用、404、加密列表、请求头透传。
- 仍缺：AC-3 与 DRM（上游无解码器）；把 PCM 送进设备播放（`PcmPlayer` 已有，未接入播放页）。

### 方案（纯 Rust）

1. **可插拔分窗**：`pholix-audio::vad` + `pholix-audio::windows`
   - 输入：单声道 16 kHz i16，512 样本/帧（32 ms），逐帧 `Scorer` 给出语音概率。
   - 切点：语音起点 0.5、静音终点 0.35 且连续 13 帧、尾部保护 1 600 ms。
   - 输出：`SpeechWindow { start_ms, end_ms, pcm }` 与「静音间隙」标记。
   - `Scorer` 默认实现为能量 VAD（零依赖、可测）；模型版（Silero ONNX）作为第二实现，
     后续用 `tract`（纯 Rust ONNX）加载，模型文件按需下载，不进仓库。
2. **转写/翻译客户端**：`pholix-audio::realtime`（协议编解码 + 长连接会话）
   - OpenAI：`session.update` / `session.input_audio_buffer.append` / `session.close` 与
     `session.updated` / `delta` / `error` / `session.closed` 事件；`error.code` 折算为
     `Limit`（额度/频率）与 `Access`（key/权限）。
   - Gemini：BidiGenerateContent 的 `setup` / `realtimeInput` / `audioStreamEnd`，支持
     `goAway` 或断线后用 `sessionResumption` 句柄重连并继续送剩余帧。
   - 豆包：v4 AST v2 的 protobuf 二进制包；自定义：`start` / `caption` / `finish` + 二进制 PCM。
   - 传输由 `pholix-net::ws::WsSession` 提供（带 `WsError` 类型化错误与读超时）。
3. **字幕落地**：`pholix-audio::caption` 把转写片段拼成带时间的 `Cue`，接到现有 `sub_tracks`
   作为「实时轨道」，不写历史、不落盘；`src/app/voice_subtitle.rs` 按提供方采样率/帧长分帧并
   把 `Delta`/`Final`/`Caption` 拼成实时字幕轨，`realtime_config` 按翻译服务优先级选路。

## 2. 系统级集成（后台播放、媒体会话、Android Auto、多音轨、DRM）

### 逐项判定（Rune `b07b195` 实测）

| 能力 | Rune | 纯 Rust 可行路径 | 结论 |
|---|---|---|---|
| iOS 后台音频 | 已激活 `AVAudioSessionCategoryPlayback` | 需 `UIBackgroundModes: audio` | **已落地**：`rune-pkg ios` 产出的 `Template` 复制 `packaging/ios/Info.plist`，已补 `UIBackgroundModes: audio`；`ios run` 调试包 plist 待工具侧同步；真机待验 |
| Android 后台播放 | 无 | 需前台 `Service`（`mediaPlayback` 类型） | **需平台胶水**（Service 类 + Manifest），按 §1 禁止 |
| 媒体会话（macOS/iOS/Windows/Linux/Web/Android） | 已提供 `rune::media::MediaSession` | — | **已落地**：`src/app/media_session.rs` 经 Rune 跨平台 `MediaSession` 接入七平台（Apple Now Playing、Windows SMTC、Linux MPRIS2、Android `MediaSession`、Web `navigator.mediaSession`），按可用性注册传输动作并同步元数据/进度，系统命令回传到播放器/剧集 |
| Android Auto | 无 | 需 Car App Service + 清单声明 | **需平台胶水** |
| 多音轨切换 | 无 | 需 `AVMediaSelectionGroup` / `TrackSelectionOverride` 等宿主接口 | **上游阻塞** |
| DRM | 无 | 需 Widevine/PlayReady SDK | **上游阻塞** |

### 结论与降级路径

- 能力矩阵见 `docs/platform-matrix.md`：每格写「现状 / 原因 / 降级 / 上游依赖」。
- 系统媒体会话（`src/app/media_session.rs`）：统一走 `rune::media::MediaSession`，按可用性注册
  Play/Pause/Toggle/Stop/Next/Previous/SeekTo，按秒节流同步元数据与进度，系统命令（含快进/快退）
  回传到播放器/剧集；离开播放页清空并释放会话。
- Android 后台播放：Rune 提供 `Player::set_background_playback` 供自带前台 `mediaPlayback`
  Service 的应用跨 `onStop` 保持音频；本应用没有前台 Service，仍以前台播放为降级路径。
- iOS 后台音频：发布模板 `packaging/ios/Info.plist` 已声明 `UIBackgroundModes: audio`；
  `rune-pkg ios run` 调试包的 plist 待工具侧同步。
- 明确降级：电视大屏场景由「应用在前台播放」覆盖；Android 后台听仍需前台服务宿主接口，
  传输键回调已由 Rune `MediaSession` 提供。

## 3. Node / Python 运行时子集

### 现状

- `pholix-node` 提供 `node:` 内置模块垫片（`path`/`fs`/`zlib`/`crypto`/`http`/`stream`/`url`/`os`/
  `process`/`timers` 等），`http.createServer` 为内存服务端；`pholix-js::NodeSpider` 进程内执行
  `node:` bundle。
- `pholix-py` 用 `rustpython-vm`，已补 `base.spider` 常用面、`runtime.net`/`runtime.dialog`/`runtime.format`
  与 `getDependence` 依赖加载。

### 方案（按插件实际用法补齐，不做「全量 Node」）

1. `node:fs` 写入族（`writeFileSync`/`appendFileSync`/`mkdirSync`/`existsSync`/`unlinkSync`/`readdirSync`），
   根目录沿用既有沙箱（应用数据目录）。
2. `node:zlib`（`deflateSync/inflateSync/gzipSync/gunzipSync`）与 `node:stream` 垫片。
3. Python 宿主补齐 `base.spider` 常用面：`http_post`、`json`、`re`、`base64`、`time`。
4. 明确不做：`child_process` 真实执行、`worker_threads`（安全与体积代价大于收益），在文档里记为「插件不支持」。

### 验收

- `node:fs` 写入族 + `pholix-py` 的 `http_post` 各带测试（真实临时目录 / 回环 HTTP）。
