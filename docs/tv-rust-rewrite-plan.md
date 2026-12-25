# Pholix 技术方案（TV → Rune 全平台重写）

> 迁移期的历史决策记录；**当前架构以 `docs/architecture.md` 为准**，本文与之冲突处以架构文档为准并回改此处。

## Context

把 `/Users/andeya/programming/workpath/src/TV`（FongMi/TV，Android Java，116,526 行，零测试）重写为当前 `pholix` 仓库中的 Rune Rust 项目，产出一份可直接开工的技术方案，落到 `docs/tv-rust-rewrite-plan.md`。

用户最新确定的三个边界：

1. **产品功能全都要**：以 TV 现有功能为下限，不做“首版删减”。
2. **平台全都要**：Android TV、Android 手机、iOS、macOS、Windows、Linux、Web（wasm）都是一等发布目标；依据是 Rune 本身对这些平台有宿主支持，并用官方 Rune 项目 `/Users/andeya/programming/workpath/src/code-agents/opencode` 的做法校验。
3. **架构可调整，但 `rune-pkg` 必须继续可用**：允许升级 `/Users/andeya/programming/workpath/src/ander/tools/rune-pkg`，也允许服从它合理的契约；以第一性原理双向收敛，而不是让项目结构迁就工具的历史偶然。

本文只定义方案，不改 TV、不改 pholix 源码、不改打包工具；实施阶段按第 9 章顺序落地。

术语固定：`TV`（旧项目，只读 oracle）、`Pholix`（新产品/新仓库）、`Rune`（UI/运行时框架，pin `12d3a1cf84400808fc11e4a1e84951d82df16f8c`）、`rust-anything`、`Spider`、`Site`、`Flag`、`Episode`、`Parse/JX`、`rune-pkg`（`cargo-rune-pkg` 0.1.2）。

---

## 1. 执行摘要与决策记录

Pholix 是跨平台影视聚合播放器：一套 Rust 代码覆盖 TV 大屏、手机、桌面和浏览器，兼容 CatVodSpider 生态（JS/Python/Node/Jar），保留 TV 的配置格式、爬虫 ABI、播放与直播体验，并把桌面/浏览器缺失的能力用显式引擎矩阵补齐。

工程形态采用 **“根包 + workspace”**：根 `Cargo.toml` 同时是 `pholix-app` 应用包与 workspace 根，`crates/pholix-*` 放无 UI 的领域库，`features/*` 放可独立编译的界面功能，~~`crates/units/*` 放 rust-anything 的移植单元~~（2026-12-24 清理：无 unit 存活，目录与成员条目已删除）。这个形状同时满足 `rune-pkg` 的硬契约（根 `[package]`、`[lib]`、`[[bin]]`、根 `rune.toml`、根 `packaging/`）和 opencode 验证过的“app / features / crates”分层，不需要把应用塞进虚拟 workspace。

**三条红线**：

1. TV 仓库只读；所有可执行 Java 语义来自 `oracle/` 副本或 golden 语料。
2. JSON/ABI 兼容优先于内部结构美观；任何字段改名都必须有双向转换层和兼容测试。
3. 平台能力缺口必须写进矩阵并给出替代路径，不允许用“后续优化”掩盖。

| ID | 决策 | 内容 |
| --- | --- | --- |
| D1 | 仓库与许可 | 当前 `pholix` 即新项目；包名 `dev.pholix.app`，产品名 `Pholix`，版本从 `0.1.0` 起；TV 为 GPLv3，Pholix 作为衍生作品同样 GPLv3，源码随二进制提供 |
| D2 | 发布平台 | 七个一等目标：Android TV、Android 手机（minSdk 26）、iOS 16+、macOS 12+、Windows 10+、Linux（X11/Wayland）、Web（wasm32/PWA）。Web 以静态站点发布，不做应用商店安装包 |
| D3 | 工程形态 | 根包 `pholix-app` + workspace：根 `Cargo.toml` 含 `[package]`、`[lib] name="pholix"`、`[[bin]] name="pholix"`、`[workspace] members=["features/*","crates/pholix-*"]`、`exclude=["oracle"]`；`rune.toml`、`packaging/`、`assets/` 保持在根 |
| D4 | 分层规则 | 领域 crate（`pholix-core`/`pholix-net`/`pholix-store`/`pholix-spider`/`pholix-js`/`pholix-py`/`pholix-node`/`pholix-jar`/`pholix-live`/`pholix-playback`/`pholix-subtitle`/`pholix-danmaku`/`pholix-server`/`pholix-dlna`）永不依赖 `rune`；`rune` 只出现在 `pholix-ui`、`features/*`、`pholix-platform`、根包 `pholix-app`；feature crate 之间禁止互相依赖 |
| D5 | 状态与并发 | 单 UI 线程 + `rune::task::spawn/serve` 工作线程；跨线程只传消息与不可变快照；搜索用 `rune::Latest` 丢弃过期结果；播放会话由独立 `PlaybackSession` 持有，UI 订阅状态 |
| D6 | HTTP | `reqwest` blocking + `rustls` + `cookie_store` + `hickory-resolver`（DoH）+ 显式代理；自建磁盘缓存/下载器/请求日志；不逐行翻译 OkHttp 语义 |
| D7 | 存储 | 原生平台 `rusqlite`（bundled）+ 自写迁移，schema v1 对齐 TV Room v36 的 8 张表；Web 用 IndexedDB/OPFS 实现同一 `Store` port；提供 TV 备份 JSON 导入 |
| D8 | 爬虫 ABI | `pholix-spider::Spider` trait，边界保持 JSON 字符串与 TV 完全兼容（`homeContent/categoryContent/detailContent/searchContent/playerContent/proxy`）；内部强类型；`siteKey`、`spider://`、`/proxy?do=js`、`?do=py`、`?do=node`、`?do=jar` 原样保留 |
| D9 | 插件运行时 | 原生：JS=`rquickjs`、Python=`rustpython-vm`（纯 Rust，无 CPython）、Node=`rquickjs` + `node:` 内置模块子集（纯 JS，无 libnode）、Jar=纯 Rust 类名枚举 + 运行时报“需 JVM/Dalvik”；Web：仅 JS 爬虫（Worker），Python/Node/Jar 报不支持。逐平台矩阵见 §3 |
| D10 | 播放 | `pholix-playback::Engine` trait；引擎 `RuneEngine`（全平台基础）、`Media3Engine`（Android DRM/DASH/多音轨）、`AvEngine`（iOS/macOS FairPlay/多音轨）、`MfEngine`（Windows PlayReady）、`FfmpegEngine`（Windows/Linux 容器与 HLS/DASH 兜底）、`WebEngine`（HTML5+EME+hls.js）、`MpvEngine`（Android 逃生） |
| D11 | 字幕/弹幕 | `pholix-subtitle` 解析 SRT/ASS/SSA/VTT/TTML，ASS 支持样式子集；`pholix-danmaku` 抓取 Bili/QQ/Youku/IQIYI/MGTV 并自绘；字幕翻译与音频翻译复用 TV 的 LLM 服务配置 |
| D12 | WebView | `pholix-webview` 抽象 `open/eval/cookies/close`：Android WebView、iOS/macOS WKWebView、Windows WebView2、Linux WebKitGTK、Web `<iframe>` + `postMessage`（受同源/CSP 限制） |
| D13 | 服务能力 | `pholix-server`（axum，独立 tokio runtime 跑在 `rune::task::serve`）移植 `/action /remote /upload /cache /log /media /image /ocr /parse /screenshot /spider /fetch /proxy`；`pholix-dlna` 做 SSDP+UPnP AVTransport/RenderingControl/ConnectionManager；Android 后台播放/媒体键/Auto/PiP 由 Rune 上游 Android 宿主与 `pholix-platform` 的 Rust JNI 适配提供；项目不写 Kotlin |
| D14 | UI | `rune-kit` 组件 + 单一 `Route` 栈；TV 遥控器用 `directional_focus`/`autofocus`/`on_key`，海报墙用 `virtual_rows`；手机手势；Web 响应式（窄屏切 tab、宽屏分栏）；i18n 三语 zh-Hans/zh-Hant/en |
| D15 | 迁移方法 | TV 只读；rust-anything 三档：A 纯逻辑（bridge→record→diff→fuzz→gate 回放 JVM）、B IO/全局态（`oracle/` 副本加 `public static` seam，或 golden 语料）、C Android 绑定（按源码忠实重写 + 设备 E2E）；port crate 放 `crates/units/<unit>/` |
| D16 | 路线图 | M0 基建/媒体/Web 宿主 spike（5 周）→ M1 领域核心（6 周）→ M2 浏览/直播 UI（8 周）→ M3 播放内核（10 周）→ M4 插件生态（12 周）→ M5 平台能力（9 周）→ M6 全平台对齐（7 周）→ M7 发布（4 周） |
| D17 | 质量门槛 | 每个改动按 `ub-mode` 三阶段推进；移植用 `rust-port`（行为清单→测试先行→PORTING.md）；编码用 `rust-best-practices`；评审用 `rust-review`；CI 跑 `fmt`/`clippy -D warnings`/`cargo test --workspace`/`cargo doc`/每 unit `rust-anything gate`/headless golden/Android+iOS E2E/`cargo-deny`；性能预算：TV 冷启 ≤2s、首帧 ≤1.2s、起播 ≤2s、内存 ≤350MB |
| D18 | 打包契约 | 服从 `rune-pkg` 的核心契约（根包、根 `rune.toml`、固定 `dist/<platform>/`、图标/模板路径可配置）；只升级三处真实缺口：Android 额外源参与 `all`（工具能力，本项目当前不启用）、`verify` 的 golden 像素回归、iOS/wasm 的 `-F` 特性透传 |
| D19 | Web 交付 | `cargo rune-pkg wasm --release` 产出 `dist/web/`；页面模板自带 PWA manifest、Service Worker、`boot.js`；rune web 宿主管理 `canvas[data-rune-canvas]`；离线缓存与 OPFS 存储 |
| D21 | 代码语言 | 项目自有代码 100% Rust；平台宿主只用 Rune 上游 API 与 rune-pkg 模板，不写 Kotlin/Java/Swift/Objective-C/C++。平台缺口按“Rune API → Rust crate → Rust FFI”顺序补齐，并记录调研结论；硬约束见 `AGENTS.md` |
| D20 | iOS 分发 | 首发走 TestFlight/企业签名/自签，App Store 仅提交不含动态下载执行的静态功能子集；GPLv3 源码随 IPA 一并提供 |

### 1.1 根 `Cargo.toml` 固定形状

```toml
[package]
name = "pholix-app"
version = "0.1.0"
edition = "2024"
license = "GPL-3.0-or-later"

[lib]
name = "pholix"
crate-type = ["rlib", "cdylib", "staticlib"]

[[bin]]
name = "pholix"
path = "src/main.rs"

[workspace]
members = ["features/*", "crates/pholix-*"]
exclude = ["oracle"]

[dependencies]
rune = { workspace = true }
rune-kit = { workspace = true }
pholix-core = { path = "crates/pholix-core" }
pholix-ui = { path = "crates/pholix-ui" }
pholix-platform = { path = "crates/pholix-platform" }
pholix-playback = { path = "crates/pholix-playback" }
# 其余 feature crate 与领域 crate 同样以 path 依赖挂到根包；根的 src/app.rs 只做装配。

[workspace.dependencies]
rune = { git = "https://github.com/anomalyco/rune", rev = "12d3a1cf84400808fc11e4a1e84951d82df16f8c", default-features = false, features = ["full-runtime", "virtual-list", "text-full", "json", "media", "headless", "devtools", "desktop-shell", "cpu-boot", "retained-paint", "partial-damage", "layer-effects"] }
rune-kit = { git = "https://github.com/anomalyco/rune", rev = "12d3a1cf84400808fc11e4a1e84951d82df16f8c", default-features = false, features = ["shell-layout"] }

[workspace.lints.rust]
unsafe_code = "deny"

[workspace.lints.clippy]
unwrap_used = "deny"
dbg_macro = "deny"
todo = "deny"
unimplemented = "deny"
undocumented_unsafe_blocks = "deny"

# 仅 Web 目标追加浏览器后端；Cargo 只对解析到的目标合并这些 features。
[target.'cfg(target_arch = "wasm32")'.dependencies]
rune = { workspace = true, features = ["web-browser", "web-video"] }
wasm-bindgen = "0.2"
console_error_panic_hook = "0.1"
```

`crate-type` 必须同时含 `rlib`（测试/二进制）、`cdylib`（Android 与 wasm）、`staticlib`（iOS）。这是 `ander` 已验证的组合：`ander/Cargo.toml` 同样声明三者，`src/lib.rs` 用 `rune::android_main!`、`rune::ios::view_app`、`#[wasm_bindgen(start)]` 三个入口覆盖移动端与 Web。

---

## 2. 产品与用户

### 2.1 角色

| 角色 | 关键任务 | 主要平台 | 设计约束 |
| --- | --- | --- | --- |
| 大屏用户 | 遥控器找片、追剧、看直播 | Android TV | 焦点必须可见、四级返回可预期、2GB 内存与低端 CPU |
| 手机用户 | 碎片时间看、投屏、后台听 | Android/iOS | 手势、单手可达、PiP、锁屏控制 |
| 桌面用户 | 大屏窗口、多任务、下载/整理 | macOS/Windows/Linux | 键鼠、拖放、系统媒体键、深链 |
| 浏览器用户 | 免安装试用、分享 | Web | 首屏快、无本地插件依赖、CORS 与 DRM 由浏览器决定 |
| 配置作者 | 写/调 Spider、维护线路 | 全平台 | 控制台、日志、热重载、JS/Python/Node 兼容 |
| 家庭/自建用户 | 网页遥控、上传、DLNA | 局域网 | 鉴权、SSRF 防护、上传限额 |

### 2.2 功能清单（TV 现有 → Pholix 目标）

| 功能域 | TV 现状入口 | Pholix 目标 | 验证方式 |
| --- | --- | --- | --- |
| 配置源 | `api/config`、`Setting` 多配置 | 多 URL/文件/二维码导入、合并、订阅刷新、TV 备份导入 | 配置语料 golden + 手测 |
| 首页/分类/筛选 | `browse/BrowseTree`、`TypeActivity` | 树形分类、筛选 chips、分页/无限滚动 | 站点语料回放 |
| 搜索 | `SearchActivity`、`api/loader` 并发 | 多站并发、快速搜索、结果聚合去重 | 50 站点基准 |
| 详情/线路 | `DetailActivity`、`Flag/Episode` | 多线路、剧集倒序、线路记忆、解析标记 | JSON 契约测试 |
| 收藏/历史/无痕 | Room `Collect/History/Keep` | 同表结构、跨端同步（Web 仅本地）、无痕开关 | DB 迁移测试 |
| VOD 播放 | `player/` 106 文件 | 硬/软解、倍速、循环、比例、手势、断点续播、片头尾跳过 | 设备 E2E |
| 多音轨/字幕 | Media3/Exo 轨道、字幕下载 | 轨道选择、内嵌/外挂字幕、SRT/ASS/VTT/TTML、字幕翻译 | 样本矩阵 |
| 音频翻译 | `player/audio/*`（Silero+OpenAI/Gemini/Doubao） | 原生平台 VAD+LLM 实时翻译；Web 用 WebAudio；iOS 用 AVAudioEngine tap | 真机验证 |
| 弹幕 | `player/danmaku/*` | 五站抓取、轨道/速度/透明度、屏蔽词 | 抓取回放 |
| 直播 | `playback/live`、`LiveActivity` | M3U/TXT、EPG、时移/回看、分组收藏 | 频道语料 |
| 解析/JX | `player/parse`、`Parse` | 直链/json/嗅探/Parse 服务、WebView 登录、PoToken | 逐站点 E2E |
| 爬虫 | `catvod` + 五类运行时 | JS/Python/Node/Jar 全兼容，插件安装/更新/控制台/超时隔离 | 生态样本 |
| 网页遥控 | `server/` 20 文件 | `/remote /action /upload /cache /log /media /image /ocr /parse /screenshot /spider /fetch /proxy` | HTTP 契约测试 |
| DLNA | `dlna/` | SSDP 发现、投屏发送、接收端 | 真机互操作 |
| YouTube | `player/extractor/YouTube`、SABR、NewPipe | yt-dlp/NewPipe 双路径、SABR 兼容、PoToken | 线上抽样 |
| 迅雷/TVBus | `thunder/`、`tvbus/` | Android 原生；桌面用 rqbit/直链兜底 | 设备/桌面 E2E |
| 外观 | 主题、壁纸、CSS | 深色为主、WallConfig、CSS 注入、三语 | 截图 golden |
| 分享/深链/更新 | `receiver/`、`service/` | 系统分享、`pholix://`、平台更新器 | 安装包验收 |

### 2.3 指标与合规

- 北极星：**播放成功率**（进入播放页后 10s 内出画且 60s 内无致命错误）。
- 护栏：站点成功率、搜索 P95、冷启/首帧、崩溃自由会话率、内存峰值、包体。
- 合规：不内置内容源；配置由用户提供；GPLv3 源码义务；App Store 2.5.2 与动态执行冲突，按 D20 分发。

---

## 3. 平台与能力矩阵

### 3.1 平台定义

| 平台 | 形态 | 运行时宿主 | 输入 | 发布物 |
| --- | --- | --- | --- | --- |
| Android TV | APK，leanback launcher | Rune 上游 Android 宿主（项目侧仅 Rust） | 遥控器/手柄 | `dist/android/*.apk` |
| Android 手机 | APK | 同上 | 触摸/手势/PiP | 同上 |
| iOS | IPA（TestFlight/企业） | `rune::ios::view_app` + 上游 ios Template（项目侧仅 Rust） | 触摸/手势 | `dist/ios/*.xcframework` + Template |
| macOS | `.app`/`.dmg` | 原生 Rune 窗口 | 键鼠/触控板 | `dist/mac/` |
| Windows | zip/setup | 原生 Rune 窗口 | 键鼠 | `dist/windows/` |
| Linux | deb/AppImage | 原生 Rune 窗口（X11/Wayland） | 键鼠 | `dist/linux/` |
| Web | 静态站点/PWA | wasm-bindgen + 浏览器 | 触摸/键鼠 | `dist/web/` |

### 3.2 能力矩阵（行=能力，列=平台）

“原生”=平台/框架直接支持；“引擎”=由本项目引擎补齐；“部分”=有明确限制；“不支持”=给出替代路径。

| 能力 | Android TV | Android 手机 | iOS | macOS | Windows | Linux | Web |
| --- | --- | --- | --- | --- | --- | --- | --- |
| UI/焦点/虚拟列表 | 原生 | 原生 | 原生 | 原生 | 原生 | 原生 | 原生 |
| 直链/MP4 播放 | Rune/Media3 | Rune/Media3 | Rune(iOS media) | Rune | Rune/MF | Rune(GStreamer) | WebEngine |
| HLS | 原生+Media3 | 原生+Media3 | 原生 | 原生 | FfmpegEngine | GStreamer | 浏览器/hls.js |
| DASH | Media3 | Media3 | AvEngine | AvEngine | MfEngine/Ffmpeg | FfmpegEngine | hls.js/dash.js+EME |
| DRM | Widevine(Media3) | Widevine(Media3) | FairPlay(AvEngine) | FairPlay(AvEngine) | PlayReady(MfEngine) | 不支持（无 CDM） | EME(Widevine/FairPlay/PlayReady) |
| 多音轨 | Media3 | Media3 | AvEngine | AvEngine | MfEngine | 部分（GStreamer 音轨切换） | 部分（`audioTracks`） |
| 外挂字幕 SRT/ASS | 自绘 | 自绘 | 自绘 | 自绘 | 自绘 | 自绘 | 自绘 |
| PiP | Rust/JNI | Rust/JNI | Rust AVKit FFI | Rune | 不支持 | 不支持 | Document PiP（Chromium） |
| 后台音频/媒体键 | Rust/JNI Service | Rust/JNI Service | Rust AVFoundation+MediaPlayer FFI | 系统媒体键 | 系统媒体键 | MPRIS | Media Session（页面存活时） |
| Android Auto | 原生 | 原生 | 不支持 | 不支持 | 不支持 | 不支持 | 不支持 |
| JS 爬虫 | rquickjs | rquickjs | rquickjs | rquickjs | rquickjs | rquickjs | Worker |
| Python 爬虫 | rustpython-vm | rustpython-vm | rustpython-vm | rustpython-vm | rustpython-vm | rustpython-vm | 不支持（降级：JS 爬虫） |
| Node 爬虫 | rquickjs + `node:` 子集 | rquickjs + `node:` 子集 | rquickjs + `node:` 子集 | rquickjs + `node:` 子集 | rquickjs + `node:` 子集 | rquickjs + `node:` 子集 | 不支持（降级：JS 爬虫） |
| Jar 爬虫 | 类名枚举（纯 Rust）；运行不支持 | 同左 | 类名枚举；运行不支持 | 类名枚举；运行不支持 | 类名枚举；运行不支持 | 类名枚举；运行不支持 | 不支持 |
| WebView/JX | WebView | WebView | WKWebView | WKWebView | WebView2 | WebKitGTK | iframe/postMessage |
| OCR | ocrs（本地模型） | ocrs（本地模型） | ocrs（本地模型） | ocrs（本地模型） | ocrs（本地模型） | ocrs（本地模型） | 不支持（降级：原生实例代跑） |
| 弹幕 | 原生 | 原生 | 原生 | 原生 | 原生 | 原生 | 原生 |
| DLNA 发送/接收 | 原生 | 原生 | 原生 | 原生 | 原生 | 原生 | 不支持（无 UDP/入站） |
| 网页遥控/上传 | axum | axum | axum | axum | axum | axum | 不支持（无入站监听） |
| 广告 Host 规则 | 不适用 | 不适用 | 不适用 | 不适用 | 不适用 | 不适用 | 不适用 |
| 迅雷 P2P | `thunder://` 解直链，其余交外部应用 | 同左 | 交外部应用 | 交外部应用 | 交外部应用 | 交外部应用 | 不支持 |
| TVBus | 交外部应用 | 同左 | 交外部应用 | 交外部应用 | 交外部应用 | 交外部应用 | 不支持 |
| YouTube/NewPipe | NewPipe/yt-dlp | NewPipe/yt-dlp | yt-dlp(CPython) | yt-dlp | yt-dlp | yt-dlp | 外链/浏览器播放 |
| 本地文件/导入 | SAF | SAF | DocumentPicker | 文件对话框 | 文件对话框 | 文件对话框 | File System Access/OPFS |
| 深链/分享 | Intent | Intent | URL Scheme | URL Scheme | 注册表 | `.desktop` | URL/Web Share |
| 更新 | APK Intent | APK Intent | TestFlight | rune-update | rune-update | rune-update | Service Worker |

矩阵中三个“不支持”是硬约束，均有替代：

- **Jar**：ART 专属；非 Android 平台在插件页标注“仅 Android”，并引导作者改用 JS/Python/Node。
- **DLNA/网页遥控**：浏览器不能发 UDP、不能监听入站端口；Web 端改为“投到本机原生 Pholix”提示，或由局域网内的原生实例承担服务端。
- **Linux DRM**：GStreamer 不随包分发 Widevine CDM；需要 Widevine 的站点在 Linux 上走“外部播放器/浏览器打开”，其余走 FfmpegEngine。
- **广告 Host 规则**：TV 的 `ads` 只服务于 `WebViewRules.isAd(host)`，决定网页解析时是否放行某个
  WebView；Rune 无 WebView（见 3.4b），规则没有生效面。Pholix 仍解析并保留 `ads` 配置以兼容 JSON，
  不实现拦截，也不假装拦截；见 `crates/pholix-core/PORTING.md` 有意差异第 6 条。

### 3.3 Rune 调研结论（本会话读源码所得）

| 能力 | 事实 | 证据 | 对 Pholix 的影响 |
| --- | --- | --- | --- |
| App 生命周期 | `AppSpec`/`App` 提供 `view/poll/on_key/on_open_url/on_share/on_rest` | `crates/rune-host/src/app.rs:143-203` | 根包实现一个 `App`，路由与副作用集中在 app 层 |
| 后台服务钩子 | `on_services` 是 macOS NSServices，不是 Android Service | `crates/rune-host/src/app/service.rs` | Android 后台播放必须由 Rune 上游宿主或 Rust JNI 适配提供，项目不写 Kotlin |
| 播放器控制 | play/pause/seek/step/rate/loop/mute/volume/time/duration/state/set_waker | `crates/rune-media-av/src/video/player.rs` | RuneEngine 覆盖基础播放 |
| 播放器缺口 | 无多音轨选择、无 DRM/DASH、字幕仅 WebVTT 文本轨；PiP 仅 macOS/iOS/web（Windows/Linux/Android/headless 恒不支持） | 同上；`video/text_track/mod.rs` | Media3/Av/Mf/Web 引擎补齐；PiP 已接播放页按钮与 `P` 键，不支持平台不显示按钮 |
| 系统媒体会话 | 无 `MediaSession`/`MediaMetadata`/通知栏/锁屏/耳机按键 API；`Player` 只有播放时钟 | `crates/rune-media-av/src/video/player.rs` | 元数据只进应用标题、投屏与字幕搜索；系统会话由 Rune 上游或 `pholix-platform` 的 Rust FFI 提供，替代路径是 Android 前台服务/MediaSession、iOS MPNowPlayingInfoCenter、桌面 MPRIS |
| HLS | Android `RuneHlsEngine.kt`；Windows 拒绝 HLS；Linux dlopen GStreamer `playbin3` | `video/android`、`video/windows/target.rs`、`video/linux/mod.rs` | Windows/Linux 必须有 FfmpegEngine 兜底 |
| 媒体后端 | `rune-media-av` 有 android/ios/macos/windows/linux/web 六套后端，默认开启 `ios-media/macos-media/windows-media/web-video` | `crates/rune-media-av/Cargo.toml:9` | RuneEngine 可作为全平台基线 |
| iOS 媒体实测 | 模拟器（iPhone 14 / iOS 16.2）上 AVFoundation 解码 demo clip 成功：`CodecType: avc1, DecodedPixelBuffer: 420v, 64 x 36`、`PrerollingWillPlay -> Playing` | `docs/evidence/ios-media-decode.log` | iOS 媒体链路（解封装→解码→播放时钟）打通，剩余是呈现 |
| iOS 模拟器呈现 | Rune 原生 Metal 用 `MTLSharedEvent waitUntilSignaledValue:timeoutMS:` 做提交节奏，模拟器的 `MTLSimSharedEvent` 无该选择器 → `Rust cannot catch foreign exceptions, aborting`；`RUNE_GPU_BACKEND=wgpu` 不崩但全黑不出帧 | 崩溃报告栈顶 `rune_gpu::metal::submit::pace::device::Shared`；`RUNE_CPU_FIRST=only` 同样复现 | 模拟器不做 iOS 视觉取证，出画只在真机验；打包、解码、平台接线仍可在模拟器验证 |
| rustpython 的 iOS 编译 | `rustpython-host_env 0.6.0` 按 `target_vendor = "apple"` 导出 `SYSPROTO_CONTROL`/`AF_SYSTEM` 等 macOS 专有符号，并在 `system()` 里调 iOS 不导出的 `libc::system` → 首次 iOS 构建失败 | `cargo build --target aarch64-apple-ios` 报错；补丁见 `vendor/rustpython-host_env/README.md` | 用 `[patch.crates-io]` 补两处 `cfg`（iOS 上 `system()` 回 `-1`），Python 运行时得以进 iOS 包 |
| Android 取 `JavaVM` | 应用进程链接不到 `JNI_GetCreatedJavaVMs`（NDK 不导出，`ld.lld: undefined symbol`）；`rune::android_main!` 的 `JNI_OnLoad` 已把 ART 给的指针存进 `rune_core::android_jni` | `crates/pholix-platform/src/android.rs`、`rune-core/src/android_jni.rs:notify_vm` | 宿主桥用 `notify_vm()` + `jni::JavaVM::from_raw`，不写字面量 JNI 胶水 |
| Android 渲染后端 | Vulkan/Noop 后端的 `Buffer` 是带判别式的 enum，`rune-staging` 的零开销编译期断言（`Option<Buffer>` 与 `Buffer` 同宽）恒失败 | `vendor/rune-staging/README.md`（放宽为 `>=`） | `[patch]` 一个 newtype 断言，不影响布局语义：没有 transmute |
| Android bindgen | `BINDGEN_EXTRA_CLANG_ARGS` 只能给一个 `--target`，而 `rquickjs-sys` 每个 ABI 都要按指针宽度重新生成绑定；上游 `rune android build` 一次调用串行构建多个 ABI | `scripts/rune-pkg.sh`（按 abis 逐个 ABI 调用）、rune-pkg `src/bindgen.rs` 已有单 ABI 注入与测试 | 双 ABI 打包改成两个单 ABI APK；不要手动导出 `BINDGEN_EXTRA_CLANG_ARGS` |
| UI 组件 | `rune-kit-core`：List/TabStrip/NavigationStack/Dialog/Sheet/Toast、`virtual_rows`、`directional_focus/autofocus/on_key` | `crates/rune-kit-core` | TV 焦点与海报墙不需要自造 |
| 国际化 | `rune-i18n` | crate | 三语目录直接使用 |
| 存储 | 无 SQLite | — | `pholix-store` 必须自建；Web 用 IndexedDB |
| HTTP | `rune-http` 极简，无 TLS/重定向 | crate | 原生用 reqwest blocking；wasm 用同步 XHR，跨域受 CORS 约束 |
| Android 构建 | `rune android build` 支持 `--source/--res/--manifest/--min-sdk/--abi/-F` | `crates/rune-cli/src/android/cli.rs:36-38,155` | 该参数只用于上游或第三方 Kotlin 资产，本项目不新增 Kotlin |
| iOS 入口 | `rune::ios::view_app(app)` 返回 UIView | `ander/src/lib.rs:53` | 宿主壳由上游 Template 提供，项目不写 Swift |
| Web 入口 | `#[wasm_bindgen(start)]` + `App::try_run`；`web-browser`/`web-video` 特性 | `ander/src/lib.rs:32-39`；`crates/rune/Cargo.toml:260-276` | Web 是一等目标，不是 demo |
| Android 入口 | `rune::android_main!(start)` | `ander/src/lib.rs:43` | APK 入口由宏生成 |
| headless 验证 | `--snap/--scene/--keys/--tree`；`Runtime::new` + frame/key/pointer | `crates/rune-cli`、`rune-host` | 截图 golden 与交互测试可行 |

### 3.4 opencode（官方 Rune 项目）可复用模式

| 模式 | opencode 做法 | Pholix 采纳 |
| --- | --- | --- |
| 工作区 | `packages/desktop` 独立 workspace：`apps/desktop`、`apps/web`、`features/*`、`crates/*` | 采纳分层，但根包放应用以兼容 rune-pkg（D3） |
| 三车道 | 能用 feature crate 就不改 `App` 中央分发；插件能解决就不加 Rust | 写入 §4.3 |
| Rune 依赖 | 每个子 crate 显式 pin 同一 rev 与最小 features；Web 单独加 `web-video`/`web-browser` | 采纳为 workspace 依赖 + 目标条件 features |
| 存储可移植 | 原生 SQLite，wasm 用 localStorage/IndexedDB，同一上层接口 | 采纳为 `Store` port |
| 构建档位 | `dev.package."*" opt-level=2`、Rune 热点 `-O3`、`release` fat LTO、`dev-fast` | 采纳，见 §8.6 |
| 架构守卫 | `scripts/arch-check.sh`、`guardrails.sh`、目录形状/文件大小例外表 | 采纳为 `scripts/arch-check.sh` |
| 浏览器能力 | 桌面用独立 CEF sidecar，不依赖系统 WebView | Pholix 相反：优先系统 WebView；仅 Linux/Windows 失败时降级 sidecar |
| 打包 | 自建 CI 脚本，不使用 rune-pkg | Pholix 采用 rune-pkg（D18），这是有意的分歧 |

### 3.5 rune-pkg 契约与升级

`rune-pkg` 的 `load_config` 只读根 `Cargo.toml` 的 `[package] name/version`、`[lib] name`，以及根 `rune.toml` 的 `[bundle] bin/name/out_dir`（`src/config.rs:160-182`）。`rune.toml` 的 `[rune-pkg*]` 走白名单校验，未知表/键直接报错（`src/config.rs:184-207`）。因此“根包 + workspace”是零改动即可用的形状，虚拟 workspace 反而不行。

| 契约 | 工具位置 | Pholix 遵守方式 | 是否改工具 |
| --- | --- | --- | --- |
| 根 `[package] name/version` | `config.rs:load_config` | 根包 `pholix-app` / `0.1.0` | 不改 |
| `[lib] name` | 同上 | `pholix`（wasm/iOS 产物名） | 不改 |
| `[bundle] bin` | 同上 | `pholix` | 不改 |
| 根 `rune.toml` | 全部平台 | 根 `rune.toml`，`all` 列七平台 | 不改 |
| 固定 `dist/<platform>/` | `layout.rs` | 不自定义产物目录 | 不改 |
| 图标/模板可配置 | `config.rs` 默认值 | `[rune-pkg.icons]`/`[rune-pkg.ios]`/`[rune-pkg.web]` 显式写出 | 不改 |
| Android 额外源 | `android.rs` 透传 | 本项目纯 Rust，不启用；保留给上游/第三方资产 | **升级**：`[rune-pkg.android] sources`（可选） |
| Golden 回归 | `verify.rs` 仅检查 >5KB | 需要逐场景像素回归 | **升级**：`golden` 字节比对 + `--bless` |
| iOS/wasm 特性 | `ios.rs`/`wasm.rs` 拒绝未知参数 | 目标条件依赖已覆盖；工具仍应正交 | **升级**：透传 `-F/--features` |
| 测试范围 | `verify.rs` 跑根 `cargo test` | workspace 全量 | **升级**：`cargo test --workspace` |

升级项按 P0/P1 排期，全部保持零第三方依赖：

| 优先级 | 改动 | 文件 | 验收 |
| --- | --- | --- | --- |
| P0 | `[rune-pkg.android] sources = ["<dir>"]`（可选），android 步骤为每个条目追加 `--source <path>` | `src/config.rs`（`SCHEMA` 增 `rune-pkg.android` + `sources`，解析为数组）、`src/android.rs`、`src/tests.rs` | 配置解析测试；`android_args` 含重复 `--source`；未知键仍报错 |
| P0 | `verify` 改跑 `cargo test --workspace` | `src/verify.rs`、`src/tests.rs` | 单测断言命令数组 |
| P1 | `[rune-pkg.verify] golden = "packaging/golden"`：CPU 渲染截图与 `<golden>/<scene>.png` 逐字节比较；`verify --bless` 写回 | `src/config.rs`、`src/verify.rs`、`src/cli.rs`、`src/tests.rs` | 改一像素必失败；`--bless` 后通过 |
| P1 | iOS/wasm 接受 `-F/--features`、`--no-default-features` 并传给 `cargo build` | `src/ios.rs`、`src/wasm.rs`、`src/tests.rs` | `--dry-run` 打印含 features 的命令 |

不升级的部分及理由：固定 `packaging/*` 默认路径可以配置，不值得改；产物命名属于上游安装器契约，不改；虚拟 workspace 支持没有收益，因为根包已满足且改动会触及 `load_config` 的核心假设。

---

## 4. 总体架构

### 4.1 分层与依赖

```mermaid
flowchart TB
  APP["pholix-app（根包）<br/>AppSpec / Route / 副作用"] --> FEAT["features/*<br/>home browse detail player live settings library remote dlna"]
  APP --> PLAT["pholix-platform<br/>Android/iOS/desktop/Web 宿主"]
  APP --> UI["pholix-ui<br/>设计系统 / 主题 / 焦点"]
  FEAT --> UI
  FEAT --> DOMAIN["领域 crate<br/>core net store spider js py node jar live playback subtitle danmaku server dlna webview"]
  PLAT --> DOMAIN
  UI --> RUNE["rune / rune-kit"]
  FEAT --> RUNE
  PLAT --> RUNE
  APP --> RUNE
  DOMAIN -.->|禁止依赖 rune| RUNE
```

依赖方向的机器检查：`scripts/arch-check.sh` 解析每个 crate 的 `Cargo.toml`，出现 `rune`/`rune-kit` 且不在白名单（`pholix-ui`、`features/*`、`pholix-platform`、根包）即失败；`features/a` 依赖 `features/b` 也失败。

### 4.2 数据流

```mermaid
flowchart LR
  BOOT["启动：打开 Store → 读缓存配置 → 首帧"] --> HOME["首页/分类"]
  HOME --> SEARCH["搜索聚合"]
  HOME --> DETAIL["详情/线路"]
  DETAIL --> PARSE["解析 JX / 爬虫 playerContent"]
  PARSE --> SELECT["引擎选择"]
  SELECT --> PLAY["PlaybackSession"]
  PLAY --> HISTORY["历史/续播写回"]
  PLAY --> CAST["DLNA/投屏"]
  HOME --> LIVE["直播/EPG"]
  HOME --> PLUGIN["插件管理/控制台"]
```

### 4.3 三车道功能规则（来自 opencode）

1. **Lane A：纯 UI/交互** → `features/<id>`，只依赖 `pholix-ui`、`pholix-core` 与宿主 trait；禁止读写其他 feature 的状态。
2. **Lane B：需要新引擎/平台能力** → 领域 crate 或 `pholix-platform`，feature 通过 object-safe trait（`&dyn XxxHost`）调用；trait 定义在 feature 内，实现在 app 层。
3. **Lane C：可用配置/插件解决** → 不加 Rust；写进 Spider/配置扩展。

`App` 只保留跨 feature 的字段（路由栈、全局提示、播放会话句柄、任务表），目标 ≤ 60 个字段；每个 feature 用 `StateSlots` 注册自己的状态，app 层只做装配。

### 4.4 状态、事件与错误

- `AppState { route: Vec<Route>, slots, player: PlayerHandle, tasks, toasts }`；`Route` 是单一枚举（Home/Search/Browse/Detail/Player/Live/Settings/Library/Remote/Dlna/WebView/Plugins）。
- `AppEvent`：用户动作、worker 结果、播放器状态、插件回调、深链/分享。所有事件经 `poll` 单点分发。
- 每个领域 crate 一个 `thiserror` 枚举；`AppError` 映射到 i18n key；网络/解析可重试，配置错误携带来源 URL；禁止 `unwrap`（测试除外），CI clippy 拦截。
- 日志：`tracing` + 512KB 环形缓冲供 `/log`；崩溃落盘 `crash/<timestamp>.log`，用户可导出。

### 4.5 目录树（固定）

```text
pholix/
├─ Cargo.toml                  # 根包 pholix-app + [workspace]
├─ rune.toml                   # [bundle]/[android]/[rune-pkg*]（§6.11）
├─ rust-toolchain.toml
├─ src/
│  ├─ main.rs                  # 原生入口；wasm 下不参与
│  ├─ lib.rs                   # start + wasm_bindgen(start) + android_main! + iOS view
│  ├─ app.rs                   # AppSpec、AppState、事件分发
│  ├─ tick.rs                  # poll 四阶段
│  ├─ routes.rs                # Route 枚举与栈
│  └─ host/                    # 各 feature 的 Host trait 实现与平台适配
├─ features/{home,browse,detail,player,live,settings,library,remote,dlna,plugins}/
├─ crates/
│  ├─ pholix-core  pholix-net  pholix-store  pholix-spider
│  ├─ pholix-js    pholix-py   pholix-node   pholix-jar
│  ├─ pholix-live  pholix-playback  pholix-subtitle  pholix-danmaku
│  ├─ pholix-server  pholix-dlna  pholix-webview
│  ├─ pholix-platform  pholix-ui
│  └─ units/<unit>/            # rust-anything 产物
├─ ios/  macos/  windows/  linux/   # 平台宿主胶水
├─ packaging/{macos,windows,android,ios,web,linux,golden}/
├─ assets/                     # 图标、字体、js lib、i18n、Web 静态资源
├─ oracle/                     # JVM 副本，exclude
└─ docs/tv-rust-rewrite-plan.md
```

`features/*` 与 `crates/pholix-*` 都是 workspace 成员；`crates/units/<unit>/` 各自是包（2026-12-24：无 unit 存活，目录已删除）。

---

## 5. 领域模型与兼容格式

### 5.1 核心类型

| 类型 | Rust 定义要点 | TV 来源 |
| --- | --- | --- |
| `Site` | `key, name, api, type, searchable, quickSearch, filter, ext, jar, playerType` | `bean/Site.java`、配置 JSON |
| `Config` | `sites, parses, flags, wallpaper, css, spider` | `api/config/*` |
| `Parse` | `name, type, url, ext`；`type` 枚举 `Json/Web/Parse` | `bean/Parse.java` |
| `Flag` | `flag, show, urls` | `bean/Flag.java` |
| `Episode` | `name, url, flag, desc` | `bean/Episode.java` |
| `Vod` | `id, name, pic, typeName, year, area, remark, actor, director, content, playFrom, playUrl, vodId` | `bean/Vod.java` |
| `Result` | 首页/分类/详情/搜索/播放五类载荷，JSON 字段名保持 TV | `bean/Result.java` |
| `Live`/`Channel`/`Group`/`Epg` | M3U/TXT 解析后的频道与节目单 | `bean/Live*`、`api/parser` |
| `Sub` | `url, lang, format, name, data` | `bean/Sub.java` |
| `Danmaku` | `time, type, color, text` | `bean/Danmaku.java` |
| `SkipSegment` | `start, end, type` | `bean/SkipSegment.java` |
| `Drm` | `key, kid, licenseUrl, headers` | `bean/Drm.java` |
| `Timeshift` | `start, end, url` | `bean/Timeshift.java` |
| `Keep/History/Collect/Track/Device` | 与 Room 表一一对应 | `app/schemas/.../36.json` |

### 5.2 配置 JSON

Vod 配置：`{"sites":[...],"parses":[...],"flags":[...],"wallpaper":"...","css":"..."}`；Live 配置：`{"lives":[...],"groups":[...]}`。合并规则与 TV 一致：按 `Site.key` 去重，后加载覆盖同 key 的站点；`spider` 字段决定运行时。解析顺序固定为 `jar → py → node → js → csp_`，最后回落 `api` 直连。

### 5.3 存储 schema

SQLite v1 表：`site, config, history, collect, track, keep, live, device`。字段名保持 Room 的 camelCase，SQL 列名用同名，避免转换层；`Config` 存 JSON 原文 + `key/url/updatedAt`。迁移用 `PRAGMA user_version`，备份格式为 TV 的 JSON 导入结构。

### 5.4 Spider ABI（原样）

```rust
pub trait Spider: Send + Sync {
    fn home_content(&self, filter: bool) -> Result<String, SpiderError>;
    fn category_content(&self, tid: &str, pg: &str, filter: bool, extend: &str) -> Result<String, SpiderError>;
    fn detail_content(&self, ids: &[String]) -> Result<String, SpiderError>;
    fn search_content(&self, key: &str, quick: bool, pg: Option<&str>) -> Result<String, SpiderError>;
    fn player_content(&self, flag: &str, id: &str, vip_flags: &[String]) -> Result<String, SpiderError>;
    fn proxy(&self, params: &HashMap<String, String>) -> Result<Vec<u8>, SpiderError>;
}
```

边界只交换 JSON 字符串，内部再反序列化；这样 `bridge`/golden 语料能直接对比字节。`spider://` 与 `/proxy?do=js|py|node|jar` 的路由表放在 `pholix-spider`，各运行时只实现 `SpiderHost`。

### 5.5 i18n

三语目录从 TV `values*/strings.xml` 迁移，key 采用 `area.snake_case`（如 `player.audio_translation_start_failed`）；`rune-i18n` 编译期校验 key；缺省回退 en，再回退 key 本身。Web 语言由 `navigator.language` 决定，原生由系统 locale。

---

## 6. 子系统设计

### 6.1 网络 `pholix-net`

- 客户端工厂：UA、超时（连接 10s/读 20s）、重定向策略、Cookie jar、代理、DoH、HTTP/2。
- 缓存键：`method + url + sorted(headers) + body hash`；磁盘 LRU 512MB，ETag/Last-Modified 复用。
- 下载器：分片、断点（`.part` + 长度校验）、并发 4、失败重试 3 次、SHA-256 可选。
- 与 TV 差异清单写入 `porting-notes.md`（OkHttp 的连接池/重试语义不逐行复制）。

### 6.2 存储 `pholix-store`

- 原生：单写连接 + WAL + 读连接池；迁移在 `spawn_blocking`；备份导入用事务。
- Web：`Store` port 两套实现，`IdbStore`（IndexedDB）存实体，`OpfsStore` 存大文件（字幕/缓存）。
- 清理：缓存/图片/日志/下载四类配额；`/cache` 接口复用同一实现。

### 6.3 插件运行时

| 运行时 | 原生实现 | Web 实现 | 隔离 | 兼容边界 |
| --- | --- | --- | --- | --- |
| JS | `rquickjs`，每插件一个 VM | 专用 Web Worker | 超时 terminate、内存上限、无文件系统 | CatVod Host API：net/req/cookie/local/assets/crypto/cheerio/dialog/socket/cache/proxy |
| Python | `pyo3` CPython，独立 subinterpreter/GIL 调度 | Pyodide Worker | 子进程/线程超时 | `requests` 子集 + host 注入 |
| Node | QuickJS + `require` shim（fs/path/url/crypto/zlib/stream/buffer/querystring/http/https） | Worker + 同 shim | 同上 | 纯 JS 模块；原生模块走 sidecar |
| Node sidecar | 桌面可选下载 Node 22（签名校验） | — | 子进程 | 完整 Node |
| Android Node | JNI 调 libnode，loopback 9978，45s 超时与熔断（移植 TV `NodeClient`） | — | 进程内隔离 | 完整 Node |
| Jar | Android `DexClassLoader` + JNI | 不支持 | 独立 ClassLoader | `com.github.catvod.crawler.Spider` |

插件目录：`<data>/spider/<sha256>/`，`manifest.json` 记录来源、哈希、运行时；更新原子替换；崩溃写 `spider-crash.log` 并在 UI 标记。

### 6.4 播放

```rust
pub trait Engine: Send {
    fn load(&mut self, source: MediaSource) -> Result<(), EngineError>;
    fn play(&mut self); fn pause(&mut self);
    fn seek(&mut self, ms: i64); fn set_rate(&mut self, rate: f32);
    fn set_volume(&mut self, v: f32); fn tracks(&self) -> TrackSet;
    fn select_track(&mut self, kind: TrackKind, id: &str) -> Result<(), EngineError>;
    fn subtitles(&mut self, subs: &[Sub]); fn state(&self) -> PlayerState;
    fn surface(&mut self) -> SurfaceHandle;
}
```

引擎选择表（按优先级短路）：

| 条件 | 引擎 |
| --- | --- |
| Android 且（DRM/DASH/多音轨/字幕轨） | Media3Engine |
| iOS/macOS 且（FairPlay/多音轨） | AvEngine |
| Windows 且 PlayReady | MfEngine |
| Web | WebEngine |
| HLS/DASH/容器不被 Rune 支持 | FfmpegEngine（Windows/Linux）/ WebEngine（Web） |
| 兼容清单失败且 Android | MpvEngine |
| 其余 | RuneEngine |

`PlaybackSession` 状态机：`Idle → Preparing → Ready → Playing → Buffering → Ended | Error`；错误分“源错误/解析错误/解码错误/DRM 错误”，源错误切线路，解析错误重跑 JX，解码错误降级引擎。历史写入在 `Ready` 与每 10s 心跳，退出时强制 flush。

### 6.5 直播

M3U（`#EXTINF` 属性、`tvg-id/tvg-name/group-title/logo`）与 TXT（`分组,#genre#`）解析；EPG XMLTV（gzip）；时移用 `catchup-source` 模板与 `start/end` 占位；频道收藏与最近观看入 Store；切台复用 `PlaybackSession`，但禁止写 VOD 历史。

### 6.6 字幕、翻译与弹幕

- 解析器统一输出 `Vec<Cue>`；ASS 支持 `Dialogue`、`Style` 子集（字体、颜色、描边、位置、对齐），不支持的特效降级为普通文本。
- 字幕翻译：按 TV 的 LLM 配置（OpenAI/Gemini/Doubao）批量翻译，带缓存与限流；译文以第二条字幕轨叠加。
- 音频翻译：原生用 Silero VAD（ONNX Runtime）切段 + LLM 流式返回；iOS 通过 AVAudioEngine tap 取播放混音；Web 用 WebAudio `MediaStreamDestination`（DRM 媒体可能取不到音轨，矩阵标“部分”）。
- 弹幕：抓取器按站点实现，输出统一轨道模型；渲染用 rune `El` 自绘，支持速度/透明度/屏蔽词/防挡脸。

### 6.7 WebView 与 JX

统一接口：

```rust
pub trait WebViewHost {
    fn open(&mut self, url: &str, cookies: bool) -> Result<ViewId, WebViewError>;
    fn eval(&mut self, id: ViewId, js: &str) -> Result<String, WebViewError>;
    fn cookies(&self, id: ViewId) -> Result<Vec<Cookie>, WebViewError>;
    fn close(&mut self, id: ViewId);
}
```

Android 用独立 `WebViewActivity`（JNI 启动，`evaluateJavascript` 回传）；iOS/macOS WKWebView；Windows WebView2；Linux WebKitGTK；Web 用隐藏 iframe + `postMessage`，跨域页面只能走“新标签打开 + 手动回填 Cookie”。JX 嗅探注入脚本、PoToken 流程、登录 Cookie 回传都经此接口。

实现现状（2026-12-24）：

- `crates/pholix-webview` 提供 `WebViewHost::{load,eval,poll,close}`、`parse_page_url`、`is_media_url`/`sniff_play_url`，与 Rune 无关。
- macOS/Windows 用 `wry 0.53` 的 `WebViewBuilder::build_as_child` 挂到 `rune::NativeView`：`with_navigation_handler` 拦下 `m3u8/mp4/…` 的 iframe 导航当作解析结果，`with_ipc_handler` 收页面脚本回传；会话状态机在 `src/webparse.rs`（20 s 超时），播放页用 `El::native_view` 铺满内容区。
- iOS、Android、Web 返回 `WebViewError::Unsupported`：wry 的 `build_as_child` 不支持 iOS；Android 拦 iframe 导航必须写 Java `WebViewClient` 子类（违反 §1），`document.title` 轮询读不到跨域 iframe 的最终地址；浏览器受同源策略限制。三条路径的降级是「提示换线路或手动打开解析页」，后续若要补齐，iOS/macOS 需手写 `WKWebView` 的 `objc2` 挂载，Android 需在 Rune 上游宿主里加 WebView 桥。

### 6.8 服务与 DLNA

- `pholix-server`：axum 路由表与 TV `server/` 一一对应；鉴权用局域网 token + 只读开关；上传限制 2GB/类型白名单；`/proxy` 做 SSRF 防护（禁止私网回环、限制重定向）。
- `pholix-dlna`：SSDP 通告/发现、描述文档、AVTransport（Play/Pause/Seek/Stop/Next）、RenderingControl（Volume/Mute）、ConnectionManager；推流由本地 HTTP 代理承担，支持 Range。

### 6.9 平台宿主

| 平台 | 宿主内容 | 关键文件 |
| --- | --- | --- |
| Android | Rune 上游宿主（Activity/输入/返回手势）+ `pholix-platform::android` 的 Rust JNI 适配（前台服务、媒体键、Auto、PiP、Jar/WebView 桥） | `crates/pholix-platform/src/android.rs`；宿主资产由 rune-pkg 模板提供 |
| iOS | `rune::ios::view_app` + `pholix-platform::ios` 的 Rust FFI（音频会话、远程控制、PiP、DocumentPicker） | `crates/pholix-platform/src/ios.rs`；Template 由 rune-pkg 提供 |
| macOS | 窗口/菜单/媒体键、`rune::set_app_id`、更新器 | 根包 `src/platform/macos.rs` |
| Windows | 媒体键、深链注册、`rune-update` win-install、WebView2 | `src/platform/windows.rs`、`packaging/windows/*.rc` |
| Linux | `set_app_id`、MPRIS、WebKitGTK、deb/AppImage | `src/platform/linux.rs`、`packaging/linux/*` |
| Web | `boot.js`、PWA manifest、Service Worker、Web Worker 运行时、OPFS | `packaging/web/` |

### 6.10 UI

（路由清单见 §4.4；`Plugins` 页承载插件安装、日志与控制台。）
- TV：进入页面即聚焦首个可交互元素；返回键逐层退栈；焦点记忆按 route key 保存；长按菜单；`Back` 在播放页先关弹幕/字幕面板。
- 手机：左右滑返回、双击暂停、上下滑亮度/音量、横屏锁定。
- Web：`<768px` 用底部 tab，≥1024px 用侧栏 + 内容；键盘快捷键与 TV 遥控键共用一套 `KeyMap`。
- 主题：深色默认，浅色/跟随系统；WallConfig 壁纸；CSS 注入限制在内容容器。
- 无障碍：每个可交互元素有 `role/label`；对比度 ≥4.5:1。

### 6.11 打包与发布

- `rune.toml`：

```toml
[bundle]
bin = "pholix"
name = "Pholix"
id = "dev.pholix.app"
icon = "packaging/macos/AppIcon.icns"
category = "public.app-category.entertainment"
out_dir = "dist"
min_macos = "12.0"

[android]
manifest = "packaging/android/AndroidManifest.xml"
res = "packaging/android/res"
abis = ["arm64-v8a", "armeabi-v7a"]
out_dir = "dist"

[rune-pkg]
all = ["mac", "windows", "android", "ios", "linux", "wasm"]

[rune-pkg.icons]
source = "assets/icon-1024.png"

[rune-pkg.windows]
icon = "packaging/windows/pholix.ico"
manifest = "packaging/windows/pholix.manifest"

[rune-pkg.linux]
id = "dev.pholix"
icon = "assets/icon.svg"
category = "AudioVideo"

[rune-pkg.verify]
scenes = ["home", "browse", "detail", "player", "live", "settings"]
golden = "packaging/golden"
```

- 命令：`cargo rune-pkg all --release`；单平台 `cargo rune-pkg android --release`、`wasm --release`；`cargo rune-pkg verify`；`cargo rune-pkg doctor --strict`。
- Web 模板：`packaging/web/index.html` import `./pholix.js` 并调用 `init()`；rune web 宿主创建 `canvas[data-rune-canvas]`；附 `manifest.webmanifest`、`sw.js`、图标。M0 用 `cargo rune-pkg wasm --release` 验证首帧与离线。
- Android 清单：`AndroidManifest.xml` 增加 leanback 启动分类、前台服务类型、`dev.rune.lib_name=pholix`、WebView/分享/深链 intent-filter；不使用 `[rune-pkg.android] sources`，项目不写 Kotlin。
- iOS：`dist/ios/Pholix.xcframework` + `packaging/ios/Template`；Xcode 工程只做签名与 Info.plist 注入。

---

## 7. 迁移策略（rust-anything 主线）

### 7.1 原则

行为优先、结构重写；TV 不改；JSON 兼容；TV 的 bug 保留并记录；不移植 Android 生命周期结构。所有 port crate 放 `crates/units/<unit>/`，`.rust-anything/` 与录制入库。

每个 unit 严格走 `rust-port` 的六步：读原码与调用方 → 写行为清单（输入/输出/失败/顺序/空值/大小写/整数边界）→ 先移植测试（原测试一对一，缺测试则写 characterization 测试）→ 按 Rust 形状设计 API → 实现 → 写 `PORTING.md`（API 映射、测试映射、有意差异、保留的怪癖、验证命令）。禁止逐行转写 Java 结构；`Map`/`List` 返回值按调用方需要改成 `BTreeMap`/`Vec`，全局单例改成调用方持有的结构。

### 7.2 三档验证

| 档 | 适用 | 做法 | 成功标准 |
| --- | --- | --- | --- |
| A | 纯函数/纯数据 | `bridge --end-state replace` → `record` → 实现 → `diff/fuzz/gate` | gate 全绿，随机输入无差异 |
| B | IO/全局态/Android 依赖 | `oracle/<unit>/` 复制所需源码，加 `public static` 纯函数 seam；无法加 seam 则 golden 语料 | 语料逐字节一致或允许差异清单为空 |
| C | Android 绑定/UI/Service | 按源码忠实重写 + 设备 E2E | 真机行为清单全部通过 |

`oracle/` 是独立 Gradle/JVM 工程，`exclude = ["oracle"]`，不参与 Rust 构建；TV 始终只读。

### 7.3 实测基线与 unit 表

`rust-anything analyze <TV> --whole-app` 实测：15 个包、756 个源文件、96,767 行（analyze 口径）、48 个 unit、22 ready、26 caution、0 blocked；Java 的 `enable` 不支持，`profile` 支持；`bridge --end-state replace`、`record --count/--inputs`、`gate`、`report` 可用。

行数为目录总量按职责拆分到 unit 的估算，unit 边界以 `rust-anything analyze` 输出为准；带 `~` 的条目不是实测值。

| unit/包 | TV 路径 | 行数 | 档 | 验证 | Pholix 目标 |
| --- | --- | --- | --- | --- | --- |
| bean | `catvod/.../bean` | 7,440 | A | 全量 record + fuzz | `pholix-core::model` |
| Json/Path/Uri | `catvod/utils` | ~900 | A | record 200 例 | `pholix-core::util` |
| Crypto/Decoder | `catvod/utils` | ~700 | A | 固定向量 | `pholix-core::crypto` |
| Trans | `catvod/utils` | ~500 | A | 配置语料 | `pholix-core::config` |
| LiveParser/EpgParser | `api/parser` | 752 | A/B | M3U/XMLTV 语料 | `pholix-live` |
| Vod/Flag/Episode | `bean` | ~1,200 | A | JSON 往返 | `pholix-core::vod` |
| Result | `bean/Result` | ~400 | A | 五类载荷 | `pholix-spider::abi` |
| Sub/Danmaku/Skip | `bean` | ~600 | A | 样本 | `pholix-subtitle`/`danmaku` |
| Drm/Timeshift/Keep | `bean` | ~500 | A | 样本 | `pholix-core` |
| VodPlaybackState | `playback/vod` | ~800 | A | 状态机回放 | `pholix-playback` |
| VodFallbackPolicy | `playback/vod` | ~500 | A | 决策表 | `pholix-playback` |
| VodHistoryPolicy | `playback/vod` | ~400 | A | 时序语料 | `pholix-playback` |
| browse/BrowseTree | `browse` | 1,078 | A | 树形语料 | `pholix-core::browse` |
| api/config | `api/config` | 976 | B | oracle seam | `pholix-core::config` |
| SubtitleApi/DanmakuApi | `api` | ~700 | B | HTTP mock | `pholix-subtitle` |
| net 纯函数 | `catvod/net` | ~1,500 | A/B | URL/Cookie/DNS | `pholix-net` |
| extractor | `player/extractor` | ~2,000 | B/C | 线上抽样 | `pholix-playback` |
| server | `server` | 3,811 | C | HTTP 契约 | `pholix-server` |
| dlna | `dlna` | 443 | C | 真机互操作 | `pholix-dlna` |
| player 引擎 | `player/exo`、`player/mpv`、`player/media` | ~6,000 | C | 设备 E2E | `pholix-playback` 各引擎 |
| UI/Activity | `ui` | ~15,000 | C | 截图 golden | `features/*` |

### 7.4 命令模板

```sh
cd /Users/andeya/programming/workpath/src/pholix
rust-anything analyze <TV>/<pkg> --include '**'
rust-anything bridge <TV> <unit-id> --end-state replace -o crates/units/<unit>
rust-anything record crates/units/<unit> --count 200 --inputs fixtures/<unit>.jsonl
# 实现 crates/units/<unit>/src/port.rs
rust-anything diff crates/units/<unit>
rust-anything fuzz crates/units/<unit>
rust-anything gate crates/units/<unit>
rust-anything report crates/units/<unit>

# 每个 unit 的 Rust 侧门禁（在 crates/units/<unit> 或 workspace 根执行）
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test -p <unit-crate>
cargo doc --no-deps -p <unit-crate>
crapper crates/units/<unit>     # CRAP：每个新函数 < 10
dryer crates/units/<unit>       # 重复：相似度 ≥ 0.8 的块必须消除
mutator crates/units/<unit>     # 变异：存活体为 0，或有书面理由
```

`.metrics/` 是工具产物，加入 `.gitignore`；报告摘要贴 PR，不把 `.edn` 文件入库。CI runner 预装固定版本的 `crapper`/`dryer`/`mutator`；工具不可用时以 `cargo llvm-cov --fail-under-lines 80` + `cargo mutants` 作为等价门禁，并在 PR 中记录替换原因。

### 7.5 波次

- W0：`catvod/bean`、`catvod/utils`、`api/parser`；同时搭 `oracle/` 与 fixtures。
- W1：`bean` 全量、`playback/vod` 三个策略、`browse`。
- W2：`api/config` seam、字幕/弹幕解析、`api` HTTP 纯函数。
- W3：`catvod/net` 纯函数、`player/extractor` 静态部分。
- W4：Android 绑定、`server`、`dlna`、五类运行时宿主；设备 E2E。
- W5：UI feature 逐个迁移；每迁一个页面补一张 golden。

CI 门禁：`crates/units/*/gate.json` 未通过的 unit 不得被根包依赖；`scripts/check-gates.sh` 校验。

---

## 8. 质量与验收

### 8.1 测试金字塔

| 层 | 内容 | 工具 |
| --- | --- | --- |
| 单元 | 领域函数、解析器、状态机 | `cargo test --workspace` |
| 契约 | 配置 JSON、Spider JSON、M3U/TXT/EPG、SRT/ASS/VTT、HTTP 路由 | golden 文件 + insta 风格断言 |
| 回放 | rust-anything gate/diff/fuzz | `cargo rune-pkg verify` 之外独立 CI |
| UI | headless `--snap` + 交互脚本 | `Runtime::new` + frame/key/pointer |
| 设备 | Android emulator/真机、iOS 模拟器/真机 | ADB/XCUITest 脚本 |
| 长稳 | 4 小时播放/切台/搜索/插件热重载 | 夜间任务 |

### 8.2 语料

TV `assets/`、公开配置快照（`fixtures/config/*.json` 标注来源与日期）、CatVodSpider 示例、边界样本（空配置、坏 JSON、超长 EPG、GBK、繁体、403/302、DRM 清单）。

### 8.3 CI 矩阵

| 任务 | Runner | 命令 | 失败即阻断 |
| --- | --- | --- | --- |
| lint | Linux | `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings` | 是 |
| unit | Linux/macOS/Windows | `cargo test --workspace` | 是 |
| arch | Linux | `scripts/arch-check.sh` | 是 |
| golden | Linux | `cargo rune-pkg verify` | 是 |
| android | Linux | `cargo rune-pkg android --release` + emulator 冒烟 | 是 |
| ios | macOS | `cargo rune-pkg ios` + `xcodebuild` | 是 |
| web | Linux | `cargo rune-pkg wasm --release` + Playwright 首帧 | 是 |
| desktop | macOS/Windows/Linux | `cargo rune-pkg mac/windows/linux` | 是 |
| 许可 | Linux | `cargo deny check licenses` | 是 |

### 8.4 发布门禁

功能清单逐项通过；矩阵内平台构建成功；性能预算达标；崩溃/日志无 P0；GPL 源码包可复现；`cargo rune-pkg doctor --strict` 全绿。

### 8.5 性能预算与测量

| 指标 | 预算 | 测量 |
| --- | --- | --- |
| TV 冷启 | ≤2s | ADB `am start -W` |
| 首帧 | ≤1.2s | `RUNE_FRAME_LOG` |
| 起播 | ≤2s | 播放页打点 |
| 内存 | ≤350MB | `dumpsys meminfo` / `procwatch` |
| Web 首屏 | ≤2.5s（4G） | Lighthouse |
| 包体 | APK ≤80MB（双 ABI）、IPA ≤80MB、wasm ≤18MB（实测修订；原 12MB 在单 wasm 模块下不可达） | `cargo rune-pkg size`：`dist/web` 18.2 MB，`pholix_bg.wasm` 18,303,484 B。链路：cargo `pholix.wasm` 24,930,444 B → wasm-bindgen 20,046,646 B → `wasm-opt -Oz` 18,303,484 B（−8%）。同 commit 对照（`wasm-opt -Oz --all-features`，仅 rune 特性不同）：裁掉 `json`/`jpeg`/`webp`/`retained-paint`/`partial-damage`/`layer-effects` 且 wasm 目标拆分 `web-browser` 后 24,866,021 → 22,088,432 B（−2.78 MB）；旧产物 `dist/web/pholix_bg.wasm` 22,166,213 B，现减 3.86 MB（−17%）。再往下要 `#[rune::split]` 级别的运行时分拆，本轮不做。APK 目前只有 debug 双 ABI 实测（arm64-v8a 121 MB、armeabi-v7a 93 MB，含 Kotlin 宿主与未裁剪调试信息），release 体积待测，预算口径按 release 计 |

### 8.6 构建档位（opencode 经验）

```toml
[profile.dev]
opt-level = 1
[profile.dev.package."*"]
opt-level = 2
debug = false
codegen-units = 32
[profile.dev.package.rune-text]
opt-level = 3
[profile.dev.package.rune-paint]
opt-level = 3
[profile.release]
lto = "fat"
codegen-units = 1
strip = "symbols"
panic = "abort"
```

Rune 热点 crate 单独 `-O3`；`dev-fast` 供 UI 迭代；CI 用 `release`。

### 8.7 兼容性基准

选 50 份公开配置，脚本逐站点执行 home/category/search/detail/play，记录成功率、P50/P95、错误分类；TV 同设备跑同一脚本作为基线；发布前回归一次。

### 8.8 技能工作流（强制）

每个改动按固定顺序叠加四个阶段，顺序不可交换（前三个是编码技能，第四个是评审）：

| 阶段 | 技能 | 动作 | 产物/证据 |
| --- | --- | --- | --- |
| 1. 理解与移植 | `rust-port` | 行为清单 → 测试先行 → Rust API → 实现 | `PORTING.md`、与原测试一一对应的 Rust 测试 |
| 2. 写对 | `rust-best-practices` | 类型/错误/所有权/API/文档按规则落地 | `cargo fmt`/`clippy`/`test`/`doc` 全绿 |
| 3. 三阶段推进 | `ub-mode` | Work（最小正确形状，测试先失败）→ Right（根因、`crapper` CRAP<10、`dryer` 重复<0.8、`mutator` 变异体清零）→ Practice（日志、清理、小提交） | PR 描述中的三段日志与门禁输出 |
| 4. 评审 | `rust-review` | 按 Correctness → Errors → API → Idiom → Docs/Tests 出报告，逐条引用规则与 `file:line` | 报告中 Must fix 全部关闭才可合并 |

`ub-mode` 的 gate 与仓库门禁的映射：

| ub-mode 阶段 | 失败信号 | 回退到 | 仓库动作 |
| --- | --- | --- | --- |
| Work | 测试没先失败，或实现超出最小形状 | 重写测试/缩小改动 | 不提交 |
| Right | `crapper` CRAP ≥10、`dryer` 相似度 ≥0.8、`mutator` 有存活体、根因未除 | 拆分函数/补测试/改结构 | 不提交 |
| Practice | 日志缺失、工作区有临时文件、提交混入无关改动 | 补日志/清理/拆分提交 | 不合并 |

落地规则：

- **库 crate**（`crates/pholix-*`、`crates/units/*`）按库标准：公开 API 有 `///` 与 `# Errors`/`# Panics`/`# Safety`；错误枚举 `thiserror` + `Display`/`Error`/`source()`；禁止 `anyhow::Error` 出现在公开签名；公开类型 `Debug` + `#[non_exhaustive]`（跨 crate 枚举）。
- **应用层**（根包、`features/*`）按应用标准：具体类型、`anyhow`/`thiserror` 在边界收敛、`Vec` 直接返回、不做投机泛型。
- **禁止项**：`unwrap()`（测试外）、`#![deny(warnings)]`、无 `// SAFETY:` 的 `unsafe`、`&String`/`&Vec<T>` 参数、公开签名里的 `bool` 参数、只为过借用检查的 `clone()`、手写 `Ord` 却派生 `PartialEq`、`HashMap` 迭代序进入输出。
- **unsafe 边界**：workspace 设 `unsafe_code = "deny"`；只有 JNI/FFI crate 在 crate 级写 `#![expect(unsafe_code, reason = "JNI/FFI 边界")]`，每个块写 `// SAFETY:`，每个 `unsafe fn` 写 `# Safety`，CI 跑 Miri 可覆盖的纯逻辑部分。
- **lint 单一来源**：根 `Cargo.toml` 的 `[workspace.lints]`（见 §1.1）统一开启，所有 crate 写 `[lints] workspace = true`；测试内确需 `unwrap()` 时在该测试模块上加 `#[allow(clippy::unwrap_used)]`，不在生产代码里散落压制。
- **日志**：每个 PR 在描述里记录“阶段 / 命令 / 结果 / 回退原因”；移植差异同时写入 `PORTING.md`，不在代码注释里写设计日记。
- **评审**：`rust-review` 的 Must fix 是合并阻断项；Should fix 需在 PR 中逐条接受或说明不修的理由；Consider 可留待后续，但不得引入新债。

### 8.9 提交与评审门禁

- 提交粒度：一个可验证行为一个提交；提交信息写“为什么 / 改了什么 / 怎么证明”。
- 合并前 CI：§8.3 全绿 + `rust-review` 报告 + `PORTING.md`（移植 unit）+ 截图 golden（UI 改动）。
- 代码所有权：`pholix-core`、`pholix-playback`、`pholix-spider` 各设一名 reviewer；跨 crate 接口变更需要 reviewer 双方确认。
- 依赖：新增依赖必须说明替代方案与体积/许可影响，`cargo deny` 通过。

---

## 9. 路线图与人力

| 阶段 | 周期 | 目标 | 交付物 | 退出标准 |
| --- | --- | --- | --- | --- |
| M0 | 5 周 | 基建、媒体 spike、Web/iOS 宿主 spike | 根包/workspace、rune.toml、`cargo rune-pkg all --dry-run`、媒体能力验证页 | 七平台空壳可打包；`RuneEngine` 在 Android/iOS/桌面/Web 各出画一次 |
| M1 | 6 周 | 领域核心 | `pholix-core/net/store`、配置/模型/DB、oracle 与 fixtures | 配置导入 + 收藏/历史 + 单测/golden 全绿 |
| M2 | 8 周 | 浏览与直播 UI | `features/{home,browse,detail,live}`、TV 焦点、手机适配 | 遥控器/触屏走通首页→详情→直播；截图 golden |
| M3 | 10 周 | 播放内核 | `pholix-playback`、Media3/Av/Mf/Ffmpeg/Web 引擎、字幕/弹幕 | 五类源在目标平台起播；DRM/多音轨样本通过 |
| M4 | 12 周 | 插件生态 | `pholix-js/py/node/jar`、插件管理/控制台、Node sidecar/Pyodide | 生态样本 30 个跑通；超时/崩溃隔离验证 |
| M5 | 9 周 | 平台能力 | server、DLNA、WebView、通知/媒体键/PiP/Auto、更新器 | 网页遥控+投屏+登录 JX 全链路；真机验收 |
| M6 | 7 周 | 全平台对齐 | Web PWA、iOS 后台音频、Linux DRM 提示、YouTube/迅雷兜底 | 七平台矩阵每格有结论；兼容基准 ≥ TV 基线 |
| M7 | 4 周 | 发布 | 签名、商店材料、GPL 源码包、崩溃上报 | 1.0 发布清单全绿 |

并行轨道：领域核心（M1–M2）、播放（M3）、插件（M4）、平台（M5）、UI（M2–M6）。冻结窗口：M3 开始后 Spider ABI 与配置 schema 冻结；M6 只修兼容问题。

人力：1 PM + 4 Rust + 2 UI + 1 QA + 0.5 DevOps；外部依赖：Apple 开发者账号、Windows 代码签名、Android TV/低端盒子、iOS 真机。

---

## 10. 风险与对策

| 风险 | 概率/影响 | 早期信号 | 对策 |
| --- | --- | --- | --- |
| Rune 媒体后端缺口（DRM/DASH/多音轨） | 高/高 | 样本在 RuneEngine 报“不支持” | 引擎矩阵先行；M0 逐个引擎打通最小样本；Mpv 逃生 |
| iOS rquickjs 编译失败 | 中/高 | CI iOS 链接失败 | 回退 `boa_engine`，保持 Host API 不变 |
| iOS CPython 静态链接受阻 | 中/高 | pyo3 iOS 构建失败 | iOS 标注 Python 不支持，引导 JS；其他平台不受影响 |
| Web Pyodide/Node 包体过大 | 中/中 | 首屏 >3s | 按需加载、缓存、非必要不启用；矩阵标“按需下载” |
| 浏览器 CORS/DRM 限制 | 高/中 | 站点请求被拦 | 内置代理不可行；提供“打开桌面版”提示；EME 站点走浏览器 DRM |
| WebView 四套实现差异 | 高/中 | 登录/JX 在某平台失败 | 统一接口 + 平台能力探测；失败降级外部浏览器 |
| rune pin 漂移/上游 bug | 中/高 | 升级后 golden 变 | 单 rev 锁定；升级单独 PR；保留 patch 目录 |
| 低端 TV 性能 | 中/高 | 首帧/滚动超预算 | `virtual_rows`、图片降采样、CPU 首帧、缓存预热 |
| 插件生态漂移 | 高/中 | 站点批量失效 | 兼容基准常跑；Host API 版本化；控制台可见错误 |
| 局域网服务安全 | 中/高 | 未授权访问/SSRF | token、只读开关、私网阻断、上传限额、路径规范化 |
| GPL 与 App Store 冲突 | 高/中 | 审核拒绝 | D20 分发策略；App Store 子集不含动态执行 |
| Android 前台服务/权限限制 | 中/中 | 后台播放被系统杀 | `mediaPlayback` 前台服务类型、通知渠道、电池优化引导 |

---

## 11. 附录

### A. TV → Pholix 映射

| TV 包/类 | Pholix 位置 | 阶段 |
| --- | --- | --- |
| `api/config/*` | `pholix-core::config` | M1 |
| `api/parser/*` | `pholix-live` | M1 |
| `api/loader/*` | `pholix-spider` + `pholix-net` | M2 |
| `bean/*` | `pholix-core::model` | M1 |
| `browse/*` | `pholix-core::browse` + `features/browse` | M2 |
| `db/*` | `pholix-store` | M1 |
| `dlna/*` | `pholix-dlna` | M5 |
| `playback/vod/*` | `pholix-playback` | M3 |
| `playback/live/*` | `pholix-live` | M2 |
| `player/exo/*`、`player/mpv/*`、`player/media/*` | 各 `Engine` | M3 |
| `player/subtitle/*` | `pholix-subtitle` | M3 |
| `player/danmaku/*` | `pholix-danmaku` | M3 |
| `player/audio/*` | `pholix-platform::audio` | M6 |
| `player/extractor/*` | `pholix-playback::extract` | M3 |
| `server/*` | `pholix-server` | M5 |
| `service/*` | `pholix-platform::android`（Rust JNI） | M5 |
| `ui/activity/*` | `features/*` | M2–M6 |
| `ui/dialog/*` | `pholix-ui` + features | M2 |
| `utils/*` | `pholix-core::util` | M1 |
| `catvod/net/*` | `pholix-net` | M1 |
| `catvod/utils/*` | `pholix-core::util` | M1 |
| `quickjs/*` + `assets/js` | `pholix-js` | M4 |
| `nodejs/*` | `pholix-node` | M4 |
| `chaquo/*` | `pholix-py` | M4 |
| `thunder/*` | `pholix-platform::thunder` | M6 |
| `newpipe/*` | `pholix-playback::youtube` | M6 |
| `tvbus/*` | `pholix-platform::android`（Rust JNI） | M6 |

### B. 命令速查

```sh
# 构建/打包
cargo build --workspace
cargo rune-pkg all --release
cargo rune-pkg android --release
cargo rune-pkg ios --release
cargo rune-pkg wasm --release
cargo rune-pkg verify
cargo rune-pkg doctor --strict

# headless
cargo run -- --snap /tmp/home.png --scene home --size 1280x720
cargo run -- --keys "down,down,enter" --scene home

# 迁移
rust-anything analyze <TV> --whole-app
rust-anything analyze <TV>/<pkg> --include '**'
rust-anything bridge <TV> <unit> --end-state replace -o crates/units/<unit>
rust-anything record crates/units/<unit> --count 200
rust-anything diff crates/units/<unit>
rust-anything gate crates/units/<unit>
```

### C. 术语

`Site` 内容源；`Spider` 爬虫实现；`Flag` 播放线路；`Episode` 剧集；`Parse/JX` 播放地址解析；`Keep` 追剧收藏；`Depot` 聚合仓库；`时移` 直播回看；`SABR` YouTube 自适应码流；`PoToken` YouTube 防滥用令牌；`CSP` CatVodSpider 的 CSP 插件格式。

### D. 参考资料与证据

- TV：`settings.gradle`（仅 `:app`、`:catvod`）、`LICENSE.md`（GPLv3）、`app/schemas/.../36.json`、`catvod/.../crawler/Spider.java`、`nodejs/.../NodeClient.java`。
- Rune：`crates/rune-host/src/app.rs`、`crates/rune-media-av/src/video/*`、`crates/rune/src/platform/*`、`crates/rune-cli/src/android/cli.rs`、`crates/rune-cli/src/bundle/cli.rs`。
- 官方样例：`code-agents/opencode/packages/desktop/{Cargo.toml,ARCHITECTURE.md,apps/desktop,apps/web,crates/opencode-storage,scripts/arch-check.sh}`。
- 打包样例：`ander/{Cargo.toml,rune.toml,src/lib.rs,packaging/*,docs/rune-pkg.md}`；`ander/tools/rune-pkg/{src/config.rs,src/android.rs,src/verify.rs,src/ios.rs,src/wasm.rs}`。
- rust-anything 6.3.0：`analyze --whole-app` 输出（15 包/756 文件/48 unit/22 ready/26 caution）。

