# 三块硬缺口：现状、方案与落点

> 待办与验收清单统一在 `docs/tasks.md`；本文件只保留技术缺口的分析与判定依据。

> 架构与分层以 `docs/architecture.md` 为准；本文只登记尚未闭合的缺口与既有方案。

> 约束：`AGENTS.md` §1（100% Rust，禁止自写平台语言胶水）、§2（Rune 优先，先核对 `Cargo.toml`
> 当前 pin 的 Rune 源码）、§5（七平台一等）。
> 每项都给出「能做什么 / 卡在哪 / 降级路径」，避免「看着像缺口、其实上游不给接口」。

## 1. 音频翻译与实时语音转写

### 现状与卡点

- `rune::Player`（平台解码）**不暴露 PCM 抽样点**。声音统一由平台播放器输出（与画面共用
  一个时钟，音画同步由 Rune 保证）；pholix 自己解码 PCM 只用于音轨翻译的识别输入：
- 自解码链路（纯 Rust）：
  - 解码：`crates/pholix-decode` 负责「容器/码流 → PCM」（symphonia AAC + ISO-MP4、裸 ADTS、
    MP3、MPEG-TS 解复用）；HLS 主/媒体列表解析支持独立音轨（`EXT-X-MEDIA TYPE=AUDIO`
    优先 `DEFAULT=YES`）与 `EXT-X-MAP` 初始化段，加密/字节范围按不支持拒绝。
    MP3 解码器随 `mp3` 特性注册，但仓库内没有真实 MP3 素材，解码路径未实测。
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
  2. 直连 MPEG-TS 音轨无法增量解码（HLS `.ts` 分段仍走 `decode_media` 解复用）；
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

## 2. 系统级集成（后台播放、媒体会话、Android Auto、多音轨、DRM）

### 逐项判定（Rune `b07b195` 实测）

| 能力 | Rune | 纯 Rust 可行路径 | 结论 |
|---|---|---|---|
| iOS 后台音频 | 已激活 `AVAudioSessionCategoryPlayback` | 需 `UIBackgroundModes: audio` | **发布模板已落地**：`packaging/ios/Info.plist` 已声明 `UIBackgroundModes: audio`（`rune-dist ios` 产出的 `Template` 复制该文件）；`rune-dist ios run` 调试包 plist 仍由工具单独生成、未含该项（待工具侧同步）；真机待验 |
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
  `rune-dist ios run` 调试包的 plist 待工具侧同步。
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

- **JAR/DEX 运行时**占清单站点 2397/2733，按平台分两条路：
  - **Android（TV/手机）**：JAR 站点全部交给系统运行时（ART）——`pholix-jar::art` 通过 JNI
    `DexClassLoader` 加载 jar、调用 jar 自带的 `Init.init(Context)`、反射调用 `Spider` 方法。
    加固 JAR（壳 dex 在 `Init.init` 里释放并加载自己的 `.so`、解密真实 dex，如饭太硬的
    `ftyguard_v8.so` + `.guard`）在这里可以运行；非 Android 平台跑不了的正是这一类。
    壳解密出的 `code_cache/sharedb/config.jar` 在建好加载器后即被壳删除（dex 留在内存），
    产物缺失不是故障。真机（Honor DIO-AN00，arm64 debug）已验证饭太硬站点首页出内容。
    宿主必须提供载荷会调用的父类方法（`api/catvod-api.dex`：`init(Context)`/`client()`/
    `safeDns()` 等，见 `api/README.md`），缺一个就是 `NoSuchMethodError`、站点 init 中断；
    第三方库同样由宿主 dex 提供（`api/host-deps.dex`：okhttp/okio/gson/sardine-android/simple-xml）。
    仍缺：载荷一处引用的 cronet okhttp transport 依赖运行时 Cronet 引擎，无法以 dex 补齐。
    壳的 `Init.getSpider(name)` 在每个新附加的 JNI 线程上第一次调用必返回 null（真机实测：
    不处理时所有 `XxxGuard` 桩都拿不到真实实例，冷启动整站 NPE），`art.rs` 在构造站点实例前
    先用一个不存在的类名把它叫醒；壳的 native 内部为何如此未查明。
  - **非 Android 原生端**：明文 JAR 走纯 Rust 的 `dexvm`（`pholix-jar::dex`），宿主垫片与按 DEX
    引用表登记的兜底 stub 见 `host*.rs`/`auto_stubs.rs`；完整链路通过 129 个站点。
    加固 JAR 在加载前按 zip 条目（`assets/*.guard`、`assets/*.so`）识别，直接报
    「该 JAR 使用原生加固（依赖 .so），仅 Android 支持」。
  - 不做的事：逆向 `.guard` 的密钥（每个加固家族一把、随时更换，且是绕开作者的保护）；
    ARM/JNI 模拟器（要模拟的是整个 Android 运行时）。
- **站点探测的代理端口与载荷代理不一致（2027-01-02 真机实锤）**：加固 JAR 的站点能出首页与详情，
  但 `playerContent` 失败。logcat：`java.net.ConnectException: Failed to connect to /127.0.0.1:9999`
  （`com.github.catvod.spider.Huashu.playerContent`）；站点依次探测 **9978 → 9999** 整个端口段，
  每个端口发 `GET /proxy?do=ck`，全部 `ECONNREFUSED`。
  载荷其实自带代理：用 `java.net.ServerSocket` 起在一个随机端口（实测 6677），
  `curl 127.0.0.1:6677/proxy?do=ck` 返回 `200 ok`。问题是站点**不用**它——「花生」把 TV 客户端的
  固定端口段写死了，只认那一段上的代理。FongMi/TV 的代理恰好监听 9999 段，所以在那边能通。
  载荷的 dex 里**没有**任何对 `catvod.Proxy` / `Spider.proxyUrl()` 的引用，TV 那套注册表对它无效。
  实验验证：把 9999 段转发到 6677 后，站点不再报 `ECONNREFUSED`，`playerContent` 能返回地址
  （失败点后移到播放器）。
  待实现：宿主在 9978–9999 段内起转发，转到载荷代理的端口；该端口是动态的，启动后从本应用
  uid 的监听列表里取（6677–7000 段内唯一的那个）。
- **Python 文件系统**：`os` 垫片只覆盖路径/随机/环境；`tempfile`、真实 `open` 写入、
  依赖落盘下载的插件仍失败。
- **仓库格式**：`{"storeHouse":[...]}`（多仓列表，如 `wx.json`）未支持，当前按无站点配置处理。
- **Node 站点**：本清单没有 `node:` 站点，运行时子集未被这批真实源覆盖（见 §3）。
