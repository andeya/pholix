# 平台能力矩阵（缺口登记）

> 架构与分层以 `docs/architecture.md` 为准；本文只登记状态与缺口。

> 用途：把"没有实现"变成可检查的承诺。每格写清 **现状 / 原因 / 降级 / 依赖**。
> 依据：Rune pin `b07b195` 源码实测 + `AGENTS.md` §1（禁止自写平台语言胶水）。
> 更新时机：任何一格状态变化时同步本表。

## 系统级能力

| 能力 | 现状 | 原因 | 降级 | 解除依赖 |
|---|---|---|---|---|
| iOS 后台音频 | 发布模板已具备条件，真机待验 | Rune 已激活 `AVAudioSessionCategoryPlayback`；`packaging/ios/Info.plist` 补 `UIBackgroundModes: audio`（`rune-dist ios` 产出的 `dist/ios/Template` 直接复制该 plist）。`rune-dist ios run` 的模拟器调试包由工具另行生成 plist，不读本文件 | 调试包仅前台播放 | 真机验收；`ios run` 调试 plist 由 rune-dist 侧同步 |
| Android 后台播放 | 不支持 | 需要前台 `Service`（`foregroundServiceType=mediaPlayback`）+ 清单声明 + Java/Kotlin 类；按 §1 不得自写平台胶水。Rune 已提供 `Player::set_background_playback` 供自带前台 Service 的应用跨 `onStop` 保持音频 | 前台播放（锁屏后音频中断） | Rune 提供 Service 宿主 API |
| 媒体会话：macOS / iOS | 已接 | `src/app/media_session.rs` 经 Rune `rune::media::MediaSession`（`MPNowPlayingInfoCenter` + `MPRemoteCommandCenter`）：按上下集可用性注册 Play/Pause/Toggle/Stop/Next/Previous/SeekTo，写标题/剧集/专辑/时长/进度；系统命令（媒体键与锁屏/控制中心按钮）回传播放器；封面经 `covers` 管线下载字节（data URI 直接解码；仅 PNG/JPEG/WebP，≤16 MiB），以 `MediaArtwork::Bytes` 写入 | 不启用 Repeat/PlaybackRate/Skip 动作；封面下载失败回退 URL（Apple 后端不抓远程 URL，故无封面） | 真机锁屏/控制中心交互验收 |
| 媒体会话：Windows | 已接（交叉编译验证） | 经 Rune `MediaSession` 接 SMTC（`rune-media-av` 的 `windows-media` 特性）：标题/剧集/专辑/时长/封面（URL 或字节）、播放状态与时间线；按钮回传 Play/Pause/Stop/Next/Previous、快进/快退（→`SeekBy(±15s)`）与时间线拖动（→`SeekTo`）；`windows_hwnd: None` 由 Rune 取本进程活动或首个可见顶层窗口，拿不到时跳过同步 | 应用内控件 | 真机交互验收 |
| 媒体会话：Linux | 已接（交叉编译验证） | 经 Rune `MediaSession` 提供 MPRIS2（`org.mpris.MediaPlayer2.pholix`）：元数据/封面 URL、`PlaybackStatus`、位置，回传 Play/Pause/Toggle/Stop/Next/Previous/SeekBy/SeekTo | 无会话总线时 `MediaSession::open` 返回不可用，应用内控件仍可用 | 真机交互验收 |
| 媒体会话：Web | 已接 | 经 Rune `MediaSession` 包 `navigator.mediaSession`：`MediaMetadata`（标题/剧集/封面 URL）、`playbackState`、`setPositionState`、`setActionHandler`（play/pause/stop/nexttrack/previoustrack/seekto/seekforward/seekbackward）；浏览器无 `mediaSession` 时降级为无会话 | — | — |
| 播放页屏幕方向（旋转） | Android 真机验证通过（2026-12-30 荣耀 X40i：竖屏点旋转 → `cur=2388x1080`，横屏 796×360 走紧凑两行底栏、控件全在窗口内，再点回到 `cur=1080x2388`）；iOS 已接，待真机复验 | `pholix-platform::orientation::set_landscape`：Android 从进程级 Application 的 ClassLoader `loadClass` 找 `PholixActivity` 再调 `setRequestedOrientation`（`SENSOR_LANDSCAPE=6` / `SENSOR_PORTRAIT=7` / `UNSPECIFIED=-1`，任意线程可用）；iOS 用 Rune `Tx::set_system_chrome(SystemChrome::new().orientations(...))`；桌面/Web 没有系统方向 API，改为把画面旋转 90°（`El::rotate` + 按窗口比例缩放）。每次点击在「请求横屏 / 请求竖屏」间翻转（按 `player_landscape` 记账——轮询线程里 `rune::memo::window_size()` 恒为 `None`） | 桌面/Web 只旋转画面，不改窗口 | — |
| 窗口始终置顶 | 已实现（桌面） | `Settings.always_on_top` 落盘；启动经 `App::window_options(WindowOptions::always_on_top)` 在首次映射前生效，原生窗口创建/重建经 `App::on_window` 缓存 `WindowHandle`；设置变更经 `apply_settings_changed` → `WindowHandle::set_always_on_top` 即时切换。设置页位于「外观与通用 → 窗口置顶」 | Wayland 下 Rune 的窗口层级调用为 no-op（合成器不允许应用自设层级）；移动/Web 只保存偏好，不生效 | Wayland 合成器协议（上游无接口） |
| 桌面单实例 / 重复打开恢复 | 已实现（macOS / Windows / Linux） | `src/app.rs::run` 在 `url_schemes` 后调用 `rune::single_instance_with("dev.pholix.app", SingleInstanceOptions::new().macos_bundled(true))`，次进程直接退出；带链接的启动经 `on_open_url` 转发，无链接的启动触发 Rune 默认重新打开：把最小化/隐藏的窗口恢复并带回前台，运行中的进程保留全部页面状态（macOS 打包应用与命令行直启均可转发）；退出后 `release_instance()` | 移动端无单实例钩子，由系统保留任务/应用状态（Android 桌面入口复用已有任务，iOS 后台恢复原页面） | — |
| 播放缓冲进度（进度条灰段） | 已接（原生 + Web） | 原生 `rune::Player` 不暴露 buffered ranges：点播起播经本地媒体中继（`src/app/media/relay.rs`，挂在 `pholix-server` 的 `/media/`，`pholix-server` 新增流式 `Response`）代理上游；HLS 播放列表 URI 全部改写成中继地址并按 `EXTINF` 时间线记录已取完/部分取完的分段，直链按已拉取字节区间占总长的比例换算；预取同样经中继并把会话交给起播。Web 直接读 `HtmlMediaElement.buffered`（`media::wasm_buffered_end`）。进度条 `player-scrub-buffered` 以灰色（`WHITE.alpha(0.40)`）画在主色进度下方。iOS 发布模板 `packaging/ios/Info.plist` 已声明 `NSAllowsLocalNetworking`（iOS 17+ ATS 默认不放行 IP 地址） | 中继未启动、直播、时长未知、非 http(s) 源或没有缓冲数据时不画灰段（回落原始地址播放）；Mac 14+ 的 `.app` Info.plist 由 `rune bundle` 固定生成、没有 ATS 例外键（待上游支持自定义 plist 键），本地 `http://127.0.0.1` 中继在该系统上会被 ATS 拦下 | 真机走查（中继请求与改写有单测，AVPlayer/ExoPlayer 实播待走查；Android/iOS 真机待验）；Rune 提供 buffered ranges API 后可移除中继；`rune bundle` 支持 ATS plist 键或改用允许的本地域名 |
| 画中画（手机桌面小浮窗） | **不支持（Android / iOS）**；macOS 与 Web 已接 | Rune `Player` 只在 macOS（AVKit `AVPictureInPictureController`）与 Web（`HTMLVideoElement.requestPictureInPicture`）实现 PiP；iOS 的 PiP 模块是显式空实现（`video/macos/mod.rs` 的 `#[cfg(target_os = "ios")] mod pip` 全部返回 `false`/no-op）；Android 视频后端没有 PiP，且 Rune Android 宿主在 `Activity.onPause`（PiP 会进入 paused）后停止帧调度，直接调 `enterPictureInPictureMode` 只会看到冻结的最后一帧。按 §1 不写 Kotlin/Swift 胶水，也不改 Rune pin | 播放页 `player-pip` 入口在不支持平台自动隐藏（`can_enter_picture_in_picture()` 返回 `false`），继续应用内全屏/前台播放；快捷键 `p` 只提示当前平台不支持 | Rune 上游补齐 iOS/Android PiP（Android 还需 PiP 期间保持渲染与播放器生命周期） |
| 画面亮度 | 已接（遮罩降级） | 跨平台没有统一的屏幕亮度 API；播放页左半屏上下滑改 `player_brightness`，舞台盖一层 `BLACK.alpha((1 - brightness) * 0.85)` 遮罩 | 只压暗应用内画面，不改系统亮度 | 系统亮度 API（Rune 宿主） |
| 媒体会话：Android 通知栏/锁屏 | 已接 | 经 Rune `MediaSession`（`dev.rune.RuneMediaSession`，API 21+，AndroidX-free）：`PlaybackState`（状态/进度/可用动作）与 `MediaMetadata`（标题/剧集/时长），`setCallback` 由 Kotlin 宿主实现，传输键回传播放器；封面由应用下载后以 `MediaArtwork::Bytes` 传入（Android 不抓远程 URL） | 无前台 Service → 锁屏后不继续后台播放 | 前台 `mediaPlayback` Service 宿主（上游未提供）；真机锁屏/通知栏验收 |
| Android Auto / Car App | 不支持 | 需 Car App Service + 清单声明（同上，平台胶水） | 手机/平板直连 | 上游 |
| 多音轨切换 | 已接 | Rune 提供 `audio_tracks()` / `active_audio_track()` / `select_audio_track()`（macOS/iOS/Windows/Linux/Android；Web 返回空）；播放页 `player-audio-track` chip（`player.audio_track_n(_named)`）与遥控菜单「画面与声音」组循环切换，不足两条不显示入口 | 使用默认音轨（单轨/Web） | 真机多音轨片源手测（见 `docs/gaps.md` §2） |
| DRM（Widevine/PlayReady） | 不支持 | 需商业 SDK 与平台集成 | 只播无 DRM 内容 | 上游 / 商业授权 |
| 自解码 PCM 抽样（音效、实时语音） | 已接入播放页 | `src/pcm.rs`：直连 HTTP `StreamDecoder`（Range 定位/退化流式）或 HLS 分段（`EXTINF` 时长）→ `PcmPlayer`（250 ms 环形缓冲 + `EqChain`）；`src/app/pcm.rs` 起播登记、平台播放器系统静音保留画面、进度/暂停/跳转（>500 ms 重定位）/音量/静音同步；`audio_pcm_available()` 读会话就绪，音效面板与音轨翻译入口随之开放 | 直播、倍速 ≠1x、直连 MPEG-TS 与取流/解码失败时回退平台播放器（无音效） | AC-3/E-AC-3 解码器；真机试听验收（见 `docs/gaps.md` §1） |
| 解码器覆盖 | **AAC（ISO-MP4 / 裸 ADTS）+ MP3 + MPEG-TS 解复用** | ADTS 读取器随 symphonia `aac` 特性注册；`pholix-decode::ts` 自带 PAT/PMT/PES 解复用（HLS `.ts` 分段路径）；MPEG-2 ADTS（Apple 编码器）按 ID 位规范成 MPEG-4；`pholix-decode::stream` 增量解码直连流（AAC/MP4/ADTS/MP3 容器，支持 symphonia seek）；MP3 解码器随 `mp3` 特性注册但**无素材**因而未验证解码 | AC-3/E-AC-3、H.265 视频、DRM 不在范围（上游无解码器）；直连 MPEG-TS 不走增量解码 | 新增格式同步本行并在测试里加素材 |

## 插件运行时

| 运行时 | Android/iOS/桌面 | Web | 现状 |
|---|---|---|---|
| JS 插件 | `rquickjs` + `pholix-js` | 同（Worker） | 完整 |
| Node 插件 | `node:` 子集：`path`/`querystring`/`events`/`buffer`/`crypto`/`url`/`http(s)`/`fs`（含写入）/`zlib`/`stream` | 同 | `child_process` 真实执行、`worker_threads` 线程、原始 `net`/`tls` 套接字**明确不提供**（调用即抛错） |
| Python 插件 | `rustpython-vm` + `pholix_host` + 生态垫片（`requests`/`bs4`/`pyquery`/`Crypto`/`cryptography`） | 不支持 | 按白名单暴露宿主能力；`json`/`re`/`base64`/`time` 用冻结标准库；无 `numpy` 等原生扩展 |
| Jar 插件 | `pholix-jar` 进程内 DEX 宿主（`dexvm`），可运行 CatVod `Spider` 插件 | 不支持（无 DEX 运行时） | 原生端可用；Web 端降级为仅枚举类名 |

## 媒体引擎

| 平台 | 出画 | 备注 |
|---|---|---|
| Android | 模拟器实跑通过（SwiftShader Vulkan）；2026-12-27 真实 HLS 起播 `first_play_ms=12265` 并连续出帧；2026-12-28 Pixel API 36 走查：竖屏安全区与底部导航正常、系统输入法弹出并可输入、横竖屏旋转布局恢复；横屏 1920×1080 走 leanback TV 布局，搜索页改用自绘软键盘（不再弹系统 IME，8 列 5 行紧凑布局完整显示）；**2026-12-30 荣耀 X40i（Android 12 / MTK MT6833）真机**：HLS 经 `vendor/rune-android` 的 AHardwareBuffer 帧路径稳定出画、进度推进、无崩溃；收藏切换与强杀重启持久化（旧库结构不匹配即重建）；全屏（进入/退出）/点画面暂停恢复/横滑快进（拖动中底栏时间与进度条跟随 HUD 预览）/长按 2x/选集浮层/更多设置/旋转往返与横屏紧凑底栏/满 1 小时时长 `h:mm:ss` 均实机走查 | 软件渲染很慢（页面过渡/首帧偶发数秒，偶发 ANR 弹窗，可用 `settings put global hide_error_dialogs 1` 隐藏）；需 `RUNE_GPU_BACKEND`/模拟器 GPU 模式为 swiftshader |
| iOS | 模拟器实跑通过：2026-12-28 在 macOS 13.7.8 的 iPhone 14 / iOS 16.2 模拟器构建、安装并渲染首页（安全区与底部导航正常，`docs/evidence/product-ios-home-2026-12-28.png`）；此前 macOS 12.6 上的 `MTLSimSharedEvent` 启动崩溃未复现 | 真机待验；本机无 iOS UI 自动化（`simctl` 不支持点击/旋转，`osascript` 无辅助功能权限），iOS 系统输入法与横竖屏交互走查待真机或 XCUITest；DRM 受上表限制，多音轨真机待验 |
| macOS | 最低支持 **macOS 13**（`min_macos = "13.0"`，与二进制 `minos` 一致）。2026-12-27 在 macOS 13.7.8 / Intel Iris Plus 真机启动通过：零配置拉取内置源、首页与封面正常显示（`docs/evidence/product-mac13-home-2026-12-27.png`）；`app()` 在 macOS 显式请求 `CpuFirst::Gpu`：13+ 的 Intel 核显与 Apple Silicon 都会交接给原生 Metal，`cargo run` 默认也有视频画面；只有显式 `RUNE_CPU_FIRST=only` 或 `auto`（Rune 自动把 13+ Intel 留在 CpuPainter）时，`video_picture_available()` 才判定无画面 → `new_clip` 改走音轨（`MediaRequest::audio()`），播放页舞台显示说明，控制与进度照常。**HLS（.m3u8）可播**：Rune b07b195 的 `asset.rs::is_hls_source` 对 `.m3u8` 跳过同步 `AVURLAsset.tracksWithMediaType:` 轨道校验（macOS 13 对 HLS 返回 0 条，轨道信息未知交给 AVPlayer），`posters.rs` 海报帧失败不拖垮 clip。2026-12-27 真机实跑（macOS 13.7.8 / Intel）：首页点《武神主宰》→ 分享页嗅探 → m3u8 音频起播 `first_play_ms=1828/2624/3218`，进度 00:06/07:40 走字，`metrics.jsonl` 落盘。远程 MP4 与本地文件正常。社区站剧集地址常是 `/share/<id>` HTML 分享页，`catalog::sniff_media` 先嗅探出真实媒体地址 | Rune Metal 后端 `MACOS_FLOOR=13`；12.x 会落到 CPU 渲染器，画不出 `NativeSurface`（挂 `.video()` 是整窗黑屏），所以产品底线定为 13；HLS 校验已由上游 Rune b07b195 放行；GPU 视频路径的 HLS 海报/轨道判定待 Apple Silicon 真机复核；显式 `RUNE_CPU_FIRST=only`/`auto` 下 Intel 回到 CpuPainter，只有声音与控制 |
| Web | 构建通过，首屏在 Chrome 验证；`cargo check`/`clippy --target wasm32-unknown-unknown` 全绿 | — |
| Windows / Linux | **未构建、未验证** | 需在对应机器上跑 `cargo dist windows` / `cargo dist linux` |

## 打包产物

| 平台 | 产物 | 验证 |
|---|---|---|
| Android | `dist/android/*.apk`（arm64-v8a / armeabi-v7a / x86_64） | 模拟器安装 + 启动 + 首屏；荣耀 X40i 真机安装 arm64-v8a release APK 并走查播放页 |
| iOS | `dist/ios/Pholix-ios.zip`、`Pholix.xcframework` | 模拟器安装 + 首屏 |
| macOS | `dist/mac/Pholix.app`（`LSMinimumSystemVersion=13.0`，adhoc 签名、x86_64 thin） | 打包产物检查 plist 与二进制 `minos` 均为 13.0；macOS 13.7.8 真机启动 + 零配置首页 |
| Web | `dist/web/index.html` + `manifest.json` | Chrome 首屏 |
| Windows / Linux | 无 | 见上 |

## 维护规则

1. 新增平台能力前，先在本表登记「现状 / 原因 / 降级 / 依赖」，再动代码。
2. 任何"上游阻塞"项，若上游出现接口，须在同一 PR 里移除降级路径并更新本表。
3. 本表与 `docs/gaps.md` 同步更新。
