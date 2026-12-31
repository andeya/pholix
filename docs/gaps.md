# 三块硬缺口：现状、方案与落点

> 架构与分层以 `docs/architecture.md` 为准；本文只登记尚未闭合的缺口与既有方案。

> 约束：`AGENTS.md` §1（100% Rust，禁止自写平台语言胶水）、§2（Rune 优先，先核对 `Cargo.toml`
> 当前 pin 的 Rune 源码）、§5（七平台一等）。
> 每项都给出「能做什么 / 卡在哪 / 降级路径」，避免「看着像缺口、其实上游不给接口」。

## 1. 音频翻译与实时语音转写

### 现状与卡点

- `rune::Player`（平台解码）**不暴露 PCM 抽样点**，但自解码 PCM 已接入播放页，音效与音轨
  翻译有了可听闭环：
  - `src/pcm.rs`：后台会话（`PcmSession` / `PcmControl`）从播放地址取流——直连走 HTTP Range
    （服务器不支持 Range 时退化为从头流式；`pholix-decode::stream::StreamDecoder` 增量解码，
    可定位容器用 symphonia `seek` 跳转）；HLS 按 `EXTINF` 累计时长选段、逐段
    `decode_media`（TS/ADTS/fMP4）；按首块实际采样率/声道打开 `PcmPlayer`。
  - `src/app/pcm.rs`：起播登记 http(s) 点播源并起会话；就绪后系统静音平台 `Player`
    （画面/时间轴不变），用户音量与静音由 `AppState::{player_volume,player_muted}` 持有并
    同步到 PCM 输出（`set_volume`/`set_muted`、`set_eq`）；每帧同步进度/播放态，进度偏差
    >500 ms 重定位解码器；倍速 ≠1x 时停会话并回退平台音频、回到 1x 自动重开；取流/解码/
    开输出失败按源记一次失败并回退平台音频（不循环重试）；离开播放页/换集关闭会话。
  - `audio_pcm_available()` 改读 PCM 会话是否就绪：音效面板（`audio_effect_step` 改设置后
    重建 `EqChain` 并 `set_eq`）与播放页/遥控菜单的「音轨翻译」入口随就绪开放。
- 自解码链路（纯 Rust）：
  - 解码：`crates/pholix-decode` 负责「容器/码流 → PCM」（symphonia AAC + ISO-MP4、裸 ADTS、
    MP3、MPEG-TS 解复用）；HLS 主/媒体列表解析支持独立音轨（`EXT-X-MEDIA TYPE=AUDIO`
    优先 `DEFAULT=YES`）与 `EXT-X-MAP` 初始化段，加密/字节范围按不支持拒绝。
    MP3 解码器随 `mp3` 特性注册，但仓库内没有真实 MP3 素材，解码路径未实测。
  - 宿主输出：`crates/pholix-platform/src/audio.rs` 的 `PcmPlayer` / `PcmSink`
    （`AudioOutputSpec::on_render` 拉模式 + `pholix_audio::EqChain`，250 ms 环形缓冲，
    `open_silent` 供无设备与 CI 使用）已可独立测试；**尚未接入播放页**。
  - 语音链路：`src/speech.rs` 提供 `resolve`（直连或 HLS 主/媒体列表展开）、
    `speech_windows`（解码 → 16 kHz 单声道 → 分窗）、`translate`（实时协议整轨翻译）与
    `silence_gaps`；回环站点测试覆盖直连、主列表展开、媒体列表直用、404、加密列表、
    请求头透传与逐段流式解码。
  - 协议与字幕：`pholix-audio::realtime` 覆盖 OpenAI、Gemini（含 `goAway`/断线恢复句柄重连）、
    豆包 v4 AST v2 protobuf 与自定义 `start`/`caption`/`finish`，传输走
    `pholix-net::ws::WsSession`（`WsError` 类型化错误与读超时）；`pholix-audio::vad` 目前只有
    能量 VAD（`EnergyVad`，模型版未实现）；`pholix-audio::caption` 把转写片段累积成带时间的
    `Caption` 行。
- 播放页已有入口面板：`src/app/voice_subtitle.rs` 按提供方优先级选路（OpenAI / Gemini /
  豆包 / 自定义），`Screen::VoiceSubtitle` 面板与译文覆盖已接；但 `speech::translate` 是
  **整轨后台任务**（整段处理完才拿到字幕），译文经 `voice.caption_at(clip.time())` 覆盖字幕层，
  不写入 `sub_tracks`、不落盘；不是随播放进度边播边出的流式转写。
- 仍缺：
  1. AC-3/E-AC-3 与 DRM 无解码器（上游无解码器）；
  2. 自解码 PCM 未覆盖场景：直播（走平台播放器）、非 1x 倍速（回退平台音频、无音效）、
     直连 MPEG-TS（增量解码不认 TS；HLS `.ts` 分段仍走 `decode_media` 解复用）；
  3. 「音轨翻译」仍是整轨后台任务，不是随播放时钟边播边出的流式转写；
  4. 带真实 key 的真机手测（转写/翻译链路）与真机试听验收。

### 方案与落点（纯 Rust）

1. **可插拔分窗**：`pholix-audio::vad` + `pholix-audio::windows`
   - 输入：单声道 16 kHz i16，512 样本/帧（32 ms），逐帧 `Scorer` 给出语音概率。
   - 切点：语音起点 0.5、静音终点 0.35 且连续 13 帧、尾部保护 1 600 ms。
   - 输出：`SpeechWindow { start_ms, end_ms, pcm }` 与「静音间隙」标记。
   - 已实现能量 VAD；模型版（Silero ONNX）作为第二实现，后续用 `tract`（纯 Rust ONNX）加载，
     模型文件按需下载，不进仓库。
2. **转写/翻译客户端**：`pholix-audio::realtime`（协议编解码 + 长连接会话，已实现）
   - OpenAI：`session.update` / `session.input_audio_buffer.append` / `session.close` 与
     `session.updated` / `delta` / `error` / `session.closed` 事件；`error.code` 折算为
     `Limit`（额度/频率）与 `Access`（key/权限）。
   - Gemini：BidiGenerateContent 的 `setup` / `realtimeInput` / `audioStreamEnd`，支持
     `goAway` 或断线后用 `sessionResumption` 句柄重连并继续送剩余帧。
   - 豆包：v4 AST v2 的 protobuf 二进制包；自定义：`start` / `caption` / `finish` + 二进制 PCM。
   - 传输由 `pholix-net::ws::WsSession` 提供（带 `WsError` 类型化错误与读超时）。
3. **字幕落地**：`pholix-audio::caption` + `src/app/voice_subtitle.rs`
   - 现状：整轨翻译完成后产出 `Caption` 时间行，`voice.caption_at(clip.time())` 在字幕层覆盖
     显示，不写 `sub_tracks`、不落盘；`realtime_config` 按翻译服务优先级选路。
   - 若要真正「边播边出」，还需把 `speech::translate` 改成按播放时钟流式送帧。
4. **PCM 播放接线（已落地）**：
   - `src/pcm.rs` + `src/app/pcm.rs`：后台会话解码直连流（HTTP Range + `StreamDecoder`）或 HLS
     分段（`EXTINF` 时长定位）→ `PcmPlayer` 出声；平台 `Player` 静音保留画面与时间轴。
     进度/暂停/跳转（偏差 >500 ms 重定位）、音量/静音与均衡链同步；失败与倍速 ≠1x 回退
     平台音频；`audio_pcm_available()` 读会话就绪状态。
   - 覆盖：`pholix-decode` 的 `stream` 增量解码（含 seek 测试）与 `hls` `EXTINF` 时长测试；
     `pcm` 模块 6 项（Range 定位/忽略 Range 退化、直连解码与跳转、HLS 选段、会话就绪/失败）；
     app 侧 4 项（接管静音与面板解锁、失败回退不重试、倍速回退与恢复、直播/本地源跳过）。
   - 仍未做：按播放时钟边播边出的流式转写（见上「仍缺」第 3 条）。

## 2. 系统级集成（后台播放、媒体会话、Android Auto、多音轨、DRM）

### 逐项判定（Rune `b07b195` 实测）

| 能力 | Rune | 纯 Rust 可行路径 | 结论 |
|---|---|---|---|
| iOS 后台音频 | 已激活 `AVAudioSessionCategoryPlayback` | 需 `UIBackgroundModes: audio` | **发布模板已落地**：`packaging/ios/Info.plist` 已声明 `UIBackgroundModes: audio`（`rune-pkg ios` 产出的 `Template` 复制该文件）；`rune-pkg ios run` 调试包 plist 仍由工具单独生成、未含该项（待工具侧同步）；真机待验 |
| Android 后台播放 | 提供 `Player::set_background_playback`（仅音频播放器） | 仍需前台 `Service`（`mediaPlayback` 类型）+ 清单声明 | **需平台胶水**（Service 类 + Manifest），按 §1 禁止；本应用无前台 Service，降级为前台播放 |
| 媒体会话（macOS/iOS/Windows/Linux/Web/Android） | 已提供 `rune::media::MediaSession` | — | **已落地**：`src/app/media_session.rs` 经 Rune 跨平台 `MediaSession` 接入七平台，按可用性注册传输动作并同步元数据/进度，系统命令回传到播放器/剧集。**封面字节已补**：复用 `covers` 下载管线（data URI 直接解码；仅 PNG/JPEG/WebP，≤16 MiB；失败按地址记 miss），Apple/Android 传 `MediaArtwork::Bytes`，Linux 用 URL，其余平台优先字节回退 URL；真机锁屏/控制中心交互待验 |
| Android Auto | 无 | 需 Car App Service + 清单声明 | **需平台胶水** |
| 多音轨切换 | **已提供**：`Player::audio_tracks()` / `active_audio_track()` / `select_audio_track(id)`（macOS/iOS/Windows/Linux/Android；Web 返回空） | — | **已落地**：播放页 `player-audio-track` chip（`player.audio_track_n(_named)`，显示「序号/总数[ · 轨名]」）与遥控菜单「画面与声音」组循环调用 `select_audio_track`；不足两条轨不显示入口，Web 无接口自然降级默认音轨；真机多音轨片源手测待验 |
| 画中画（iOS/Android 桌面小浮窗） | 无实现（iOS 的 PiP 模块是空实现，Android 后端无 PiP） | 需上游补齐 PiP 生命周期（Android 还需 PiP 期间保持帧调度，Rune 宿主在 `Activity.onPause` 停帧） | **上游阻塞**；播放页 `player-pip` 入口按 `can_enter_picture_in_picture()` 自动隐藏，macOS 与 Web 已具备 |
| 桌面单实例 / 重复打开恢复 | 已提供 `single_instance_with` 与默认 `on_reopen` 恢复 | — | **已落地**：`run()` 接入单实例守卫，重复启动把链接转发给 `on_open_url` 或无链接触发重新打开，窗口回前台并保留当前页面 |
| 桌面窗口置顶 | 已提供 `WindowOptions::always_on_top` / `WindowHandle::set_always_on_top` | — | **已落地**：设置「窗口置顶」落盘并即时切换；Wayland 下为 no-op |
| DRM | 无 | 需 Widevine/PlayReady SDK | **上游阻塞** |
| 播放缓冲进度 | `Player` 不暴露 buffered ranges | 本地媒体中继：`pholix-server` 流式 `Response` + `src/app/media/relay.rs` 代理 HLS（改写播放列表、按 `EXTINF` 分段统计）与直链（按 Range 字节覆盖统计），Web 读 `HtmlMediaElement.buffered`；进度条灰段 `player-scrub-buffered` | **已落地**：中继不可用/直播/时长未知时回落原始地址且不画灰段；本地中继与 HLS 改写、直链 Range、字节范围分段有单测；真机播放走查待验；macOS 14+ 的打包 Info.plist 缺 ATS 例外（iOS 模板已加 `NSAllowsLocalNetworking`）待 `rune bundle` 上游支持 |

### 结论与降级路径

- 能力矩阵见 `docs/platform-matrix.md`：每格写「现状 / 原因 / 降级 / 上游依赖」。
- 系统媒体会话（`src/app/media_session.rs`）：统一走 `rune::media::MediaSession`，按可用性注册
  Play/Pause/Toggle/Stop/Next/Previous/SeekTo，按秒节流同步元数据与进度，系统命令（含快进/快退）
  回传到播放器/剧集；离开播放页清空并释放会话。封面字节经 `covers` 管线下载后传入
  （Apple/Android 必须字节，Linux 只用 URL），下载失败回退 URL。
- Android 后台播放：Rune 提供 `Player::set_background_playback` 供自带前台 `mediaPlayback`
  Service 的应用跨 `onStop` 保持音频；本应用没有前台 Service，仍以前台播放为降级路径。
- iOS 后台音频：发布模板 `packaging/ios/Info.plist` 已声明 `UIBackgroundModes: audio`；
  `rune-pkg ios run` 调试包的 plist 待工具侧同步。
- 多音轨：Rune pin 已提供音轨枚举与切换接口，播放页与遥控菜单已接入；单轨或 Web 无接口时
  隐藏入口、使用默认音轨。
- 明确降级：电视大屏场景由「应用在前台播放」覆盖；Android 后台听仍需前台服务宿主接口；
  Android Auto、DRM 保持不支持。

## 3. Node / Python 运行时子集

### 现状（已落地）

- `pholix-node` 提供 `node:` 内置模块垫片（`path`/`querystring`/`events`/`buffer`/`crypto`/`http(s)`/
  `url`/`os`/`process`/`timers`/`stream`/`assert`/`util`/`tty`/`dns`/`module`/`async_hooks`/`axios`
  与 `fs`/`zlib`）；`http.createServer` 为内存服务端；`pholix-js::NodeSpider` 进程内执行
  `node:` bundle。
  - `node:fs` 写入族（`writeFileSync`/`appendFileSync`/`mkdirSync`/`existsSync`/`unlinkSync`/
    `readdirSync`）已落地，根目录沿用既有沙箱（插件数据目录），含越界拒绝测试。
  - `node:zlib`（`gzipSync`/`gunzipSync`/`deflateSync`/`inflateSync` 及回调形式）与
    `node:stream` 最小实现（`Stream`/`Readable`/`Writable`/`Duplex`/`Transform`/`PassThrough`/
    `pipeline`）已落地；`pholix-js` 测试覆盖写入、越界、zlib 往返与 `PassThrough` 管道。
- `pholix-py` 用 `rustpython-vm`，已补 `base.spider` 常用面、`runtime.net`/`runtime.dialog`/
  `runtime.format` 与 `getDependence` 依赖加载；`pholix_host` 提供 `http_get`/`http_post`/
  `net_request`/Cookie/UA/base64/日志；`json`/`re`/`base64`/`time` 由 RustPython 冻结标准库提供，
  插件可直接 `import`；回环 HTTP 测试覆盖 `http_post`，生态垫片覆盖 `requests`/`bs4`/`pyquery`/
  `Crypto`/`cryptography`。

### 明确不做

- `child_process` 真实执行：`node:child_process` 模块存在，但 `spawn`/`exec`/`execFile`/`fork`/
  `execSync`/`execFileSync` 调用即抛错；
- `worker_threads` 真实线程：只提供主线程标识（`isMainThread=true`、`threadId=0`），`Worker`
  构造即抛错；
- 原始 TCP/TLS 套接字：`net.connect`/`tls.connect` 调用即抛错，HTTP 统一走 `pholix-net`；
- 原生 npm 二进制包；Python 依赖 Android/Java 桥的方法（`getActivity`/`proxyUrl`/`danmakuUrl`）。

### 验收（已满足）

- `node:fs` 写入族 + `pholix-py` 的 `http_post` 各带测试（真实临时目录 / 回环 HTTP）。

## 4. 真实内容源清单验证的规则执行缺口（2026-12-31）

输入 `scripts/sources-list.txt`（79 个唯一地址，用户提供），扫描命令
`bash scripts/sources-matrix.sh`；逐源逐站结果在 `target/sources-matrix/report.{json,md}`
（归档副本 `docs/evidence/sources-matrix/`）。它不进默认 CI（外网、`#[ignore]`）。

### 已补齐（本轮修复）

- **配置宽松解析**：`//`、`/* */` 注释、尾逗号、BOM（`pholix_core::config::parse_json`），
  修复 `raw.githubusercontent.com/liu673cn/box/main/m.json`、`xhztv.top/4k.json` 这类生态配置。
- **`;md5;` 元数据**：`spider`/`jar`/插件 `api` 的 `url;md5;<hex>` 形式下载时只取前半段；
  md5 只当磁盘缓存版本标记，不硬校验（伪装成 `.png`/`.jpg` 的 JAR 常被 CDN 转码）。
- **相对插件路径**：`./js/x.js`、`py/x.py`、`./jar/all.jar` 按配置来源地址补全
  （`parse_json_with_base`；App 的远端配置、内置源与扫描器都传 base）。
- **drpy2 规则对象**：JS 宿主支持 `export default {home, category, detail, play...}` 并把
  返回的 JSON 文本直接透传（此前只认 `Spider` 子类），修复爱奇艺/优酷/腾讯/B 站等 drpy 站点。
- **Python 垫片**：`random`（此前依赖 `os.urandom` 直接 import 失败）、`os`/`os.path` 常用面、
  `Crypto.Cipher.ARC4`、`requests.adapters`。

### 仍缺（按影响排序，报告可复算）

- **JAR/DEX 运行时**占清单站点 2397/2733，是唯一的大头。宿主已补齐 OkHttp 拦截器链、
  `Executors`/`TimeUnit`/`File`/`Application`/`ActivityThread`/`Build` 等常用面，并按 DEX
  引用表给宿主未实现的外部类自动登记兜底 stub（`pholix-jar::auto_stubs`）；
  完整链路通过的站点 118 → 129，首页通过数明显上升（如 `api.json` 28 → 50）。
  剩余失败按性质分：
  - **原生加固 JAR**（约 1030 站，占 JAR 站点 43%）：`classes.dex` 只剩装载壳，真实爬虫类在
    `.so` 里由 native `getSpider` 解密装载（如 `wex.json`、王二小、挺好系列）。没有 Android
    运行时无法执行，Rust 生态也没有可用的 ARM/JNI 模拟器；错误文案已改为
    「该 JAR 使用原生加固（依赖 .so），当前运行时不支持」。
  - **加密 DEX**（×33）同样明确不支持。
  - **依赖 TVBox 本地服务**的站点（`127.0.0.1:9978`）与外部已失效的 JAR 下载（404/403、×98）。
  - **插件内空指针**（×479，集中在 `摸鱼`/`fish.json`/`m.json` 几个混淆加固 jar 家族）：
    构造或 `init` 阶段在加固路径上触发，需逐 jar 分析，当前未继续投入。
- **Python 文件系统**：`os` 垫片只覆盖路径/随机/环境；`tempfile`、真实 `open` 写入、
  依赖落盘下载的插件仍失败。
- **仓库格式**：`{"storeHouse":[...]}`（多仓列表，如 `wx.json`）未支持，当前按无站点配置处理。
- **Node 站点**：本清单没有 `node:` 站点，运行时子集未被这批真实源覆盖（见 §3）。
