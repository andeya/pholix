# Pholix 架构（当前实现）

> 本文是**当前架构的权威描述**。
> 所有数字为 2026-12-25 实测（`wc -l`、`bash scripts/quality.sh`、`cargo pkg size`），
> 每个结论都可用文中命令重跑。

## 1. 目标与约束

跨平台影视聚合播放器，七平台一等目标：Android TV、Android 手机、iOS、macOS、Windows、
Linux、Web。硬约束（`scripts/arch-check.sh` 每次机检）：

1. 项目自有代码 100% Rust；平台入口只用 Rune 提供的 Rust API。
2. 只有 `pholix-ui`、`pholix-platform`、`features/*`、根包可依赖 `rune` / `rune-kit`。
3. 领域 crate 不依赖 `features/*`、`pholix-ui`、`pholix-platform`；`features/*` 互不依赖。
4. 系统 WebView 的平台集合全仓只有一种写法（macOS/Windows/Linux/iOS）。
5. 每个 crate `[lints] workspace = true`；`unsafe_code = "deny"`，`unwrap/expect` 受 lint 约束。

## 2. 分层

```
入口        src/lib.rs（桌面 run / wasm start / iOS view_app / Android android_main!）
装配层      src/app.rs + src/app/*（AppState、分派、通道、视图装配）
            src/catalog.rs（站点用例编排）、src/speech.rs（自解码语音链路）、src/webparse.rs
            src/pcm.rs（自解码 PCM 播放会话：直连流 / HLS 分段 → PcmPlayer，与平台播放器同步）
页面层      features/*（每屏的纯视图；只读 AppState 的切片 + Theme）
领域层      crates/pholix-*（22 个 crate，见 §3）
运行时补丁  vendor/（rustpython-host_env 只改 cfg 不改行为；rune-android 是 Android 宿主 Kotlin 最小补丁，经 rune.toml 的 rune_kotlin_dir 覆盖）
```

实测规模（`wc -l`）：根包 25,784 行（`src/app.rs` 986 + `src/app/` 21,824 含测试体 5,953 + 其它 2,974）；
`features/` 7,040 行；`crates/` 22 个 crate。

## 3. crate 依赖图（实测，只有这些边）

```
pholix-core ──────────────┐  (模型/配置/弹窗/搜索，零重量依赖)
pholix-store ─────────────┤  (KV 与 SQLite 历史)
pholix-net ───────────────┤  (HTTP/WS/DNS/下载/缓存)
pholix-playback ── core, store            (播放策略、SABR 协议)
pholix-spider ──── core, net              (站点探测与解析)
pholix-py   ────── net, spider            (Python 插件宿主)
pholix-node ────── (node: 子集，纯 Rust)   (JS 插件内置模块)
pholix-js   ────── core, net, node, spider (JS 插件宿主)
pholix-subtitle ── (字幕/翻译纯逻辑)
pholix-decode ──── (容器/解码/HLS/TS)      ← 本轮新增
pholix-audio ───── net, playback          (分窗/EQ/字幕累积/实时协议)
pholix-danmaku ─── (弹幕解析/布局)
pholix-live  ───── (直播源解析)
pholix-ocr   ───── (截图 OCR)
pholix-jar   ───── (字节码/资源包)
pholix-server ──── core, jar, net, ocr    (网页遥控/上传/代理/调试)
pholix-remote ──── core, server, net      (遥控协议与状态)
pholix-youtube ─── decode, playback       (SABR 会话、提取、传输)
pholix-ui   ───── rune, rune-kit          (Theme/原语/响应式/通用播放器组件：控制坞/顶栏/HUD/错误面板/无画面提示/播放信息/弹幕/字幕/片头片尾标记)
pholix-webview ── (trait + HasWindowHandle 适配)
pholix-platform ─ core, net, webview, audio, playback (宿主能力：播放/音频/更新/通知/JNI)
```

注：`pholix-audio` 依赖 `pholix-net`（实时协议走 `ws::WsSession`）与 `pholix-playback`（特效参数）；
它与 `pholix-decode` 之间没有依赖边 —— 两者由根包的 `src/speech.rs` 串起来（解码 → 分窗）。
Web 目标不编译 `pholix-audio/realtime` 与根包的 `speech`。

## 4. 应用层模块图（`src/app/`）

| 文件 | 行数 |
|---|---|
| `app/actions.rs` | 1767 |
| `app/bootstrap.rs` | 1578 |
| `app/cast.rs` | 714 |
| `app/chatgpt.rs` | 353 |
| `app/config.rs` | 410 |
| `app/core.rs` | 1386 |
| `app/covers.rs` | 465 |
| `app/danmaku.rs` | 273 |
| `app/data_transfer.rs` | 703 |
| `app/dialog.rs` | 827 |
| `app/dialog_session.rs` | 81 |
| `app/dialog_state.rs` | 519 |
| `app/fonts.rs` | 140 |
| `app/keys.rs` | 733 |
| `app/library.rs` | 1482 |
| `app/live.rs` | 1013 |
| `app/media.rs` | 100 |
| `app/media_session.rs` | 540 |
| `app/nav.rs` | 230 |
| `app/open_url.rs` | 141 |
| `app/pcm.rs` | 214 |
| `app/playback.rs` | 317 |
| `app/player.rs` | 1884 |
| `app/player_remote.rs` | 523 |
| `app/poll.rs` | 902 |
| `app/services.rs` | 959 |
| `app/setup.rs` | 329 |
| `app/silence.rs` | 107 |
| `app/state.rs` | 244 |
| `app/store.rs` | 662 |
| `app/subtitle.rs` | 1023 |
| `app/subtitle_services.rs` | 744 |
| `app/tap.rs` | 780 |
| `app/tests.rs` | 13352 |
| `app/translation.rs` | 372 |
| `app/update.rs` | 66 |
| `app/view.rs` | 3694 |
| `app/voice_subtitle.rs` | 354 |
| `app/web.rs` | 229 |
| `app/window.rs` | 42 |
| `app/windows.rs` | 181 |

页面路由（2026-12-31 起）：`AppState.screen` 是当前页，`AppState.nav: Vec<Screen>` 是返回栈（栈顶 = 上一层）；`nav.rs` 归口路由模型——`push_screen`（子页进栈）/ `jump_screen`（顶层目的地清栈）/ `pop_screen`（返回弹栈，空栈用 `Screen::parent()` 兜底）/ `enter_player`（进入播放页，来源页进栈）；`Screen::is_overlay()` 标记不进栈的浮层（选集·线路、音效、音轨翻译、弹幕搜索、设置浮层）；`back()` 先收页内层与错误层，再按「浮层→宿主、普通页→弹栈、首页/网页/弹窗/播放/更新→收尾后弹栈」分派。新增入口只调用这些方法，不再新增 `*_back` 字段。

页面状态在 `features/*` 里只保留纯视图；`features/{dlna,library,remote}` 仍是占位（后续单元）。

## 5. 数据流（端到端）

1. **点播**：`PHOLIX_CONFIG`（本地/远端）→ `pholix-core::config` 解析 → Depot 选择 →
   `src/catalog.rs` 用 `pholix-spider`/插件（JS/PY）取首页/分类/列表/详情 →
   `AppState` 存页面状态 → `features/*` 渲染 → 起播（`rune::Player` 或自解码）。
2. **自解码语音链路**（音频翻译输入侧）：播放地址 → `src/speech.rs` 解析 HLS 主/媒体列表 →
   直连字节或分段拼接 → `pholix-decode::decode_media`（TS 解复用 / 裸 ADTS 规范 / 容器解码）→
   16 kHz 单声道 → `pholix-audio::windows` 分窗 → `pholix-audio::realtime`（OpenAI 实时翻译）。
3. **自解码 PCM 播放**：起播源 → `src/pcm.rs`（直连 HTTP `StreamDecoder` / HLS 分段按 `EXTINF`
   定位 → `PcmPlayer`，250 ms 环形缓冲 + `EqChain`）与平台 `rune::Player` 并行（画面/时间轴，
   系统静音）；进度/暂停/跳转/音量/静音由 `src/app/pcm.rs` 每帧同步，失败或倍速 ≠1x 回退平台音频。
4. **直播**：`pholix-live` 解析 M3U/TXT → EPG（XMLTV）→ 频道/节目双列表 → 播放。
5. **插件**：`pholix-js`（rquickjs，含 `node:fs`/`node:zlib` 子集）与 `pholix-py`（rustpython 白名单）
   共用同一份 `fl`/`net`/`local` 语义；类式插件按 `Spider` 子类约定实例化。
6. **遥控/投屏**：`pholix-server`（HTTP + `/proxy` + 上传 + 调试）→ `pholix-remote`（配对/动作/状态）
   → `AppState` 应用动作；DLNA 由 `pholix-dlna` 提供搜索/控制/媒体代理。
7. **网页解析**：`src/webparse.rs` + `pholix-webview`（wry 子视图，四平台同一 `cfg` 集合）。

## 6. 验证体系

| 层 | 手段 | 现状 |
|---|---|---|
| 单元/行为 | `cargo test --workspace` | 800+ 项，全绿 |
| 分层/风格 | `bash scripts/arch-check.sh`、`clippy -D warnings`、`fmt --check` | 全绿 |
| 复杂度/重复 | `bash scripts/quality.sh`（crapper/dryer） | `cc_over_10=164 dup_ge_080=190 dup_ge_090=9` |
| 像素回归 | `rune-pkg headless --baseline packaging/golden` | `home` 逐字节稳定 |
| 端到端 | `scripts/e2e.sh`（本地语料站点 + 真机/模拟器） | mac 交互链路、android 模拟器、web 构建 |
| 真机 | iOS 模拟器、Android 模拟器、macOS 13+ 实机 | 已跑，证据在 `docs/evidence/` |

## 7. 构建与体积/性能档

`Cargo.toml` 的发布档设计（详见文件内注释）：

- `release`：体积优先（桌面/移动/Web 发布统一走这一档）。`opt-level = "z"`、`lto = "fat"`、
  `codegen-units = 1`、`strip = "symbols"`、`panic = "unwind"`、`incremental = false`。
  `rune-text`/`rune-paint`/`rune-layout`/`rustpython-vm`/`rquickjs` 按包提回 `opt-level = 3`：
  文本整形、布局与光栅化决定每帧耗时，Python/JS 运行时决定插件与解析的吞吐，单独降档
  得不偿失。
  panic 用 unwind 而非 abort：Rune 的 Android JNI 入口（`jni_guard`）和后台站点线程靠
  `catch_unwind` 把单帧/单站点异常收住，abort 会让一次解析异常直接杀掉进程。
- Android 打包：rune-pkg 在非 debug 时加 `--strip=symbols --compress-native-libs`
  （`[rune-pkg.android] strip/compress_native_libs`），`rune.toml` 的 `[android]` 再开
  `minify = true` 让 R8 收缩 DEX；自有 Kotlin 宿主类被 JNI 按名访问，keep 规则在
  `packaging/android/proguard-rules.pro`。`rune android` 不接受自定义 profile，体积只能靠
  这些 flag/配置 + release 档开关。
- Web：`rune-pkg wasm` 固定 `wasm-opt -Oz`（binaryen 缺失时保留未优化产物并报尺寸）。
- 开发工具按目标隔离：根包 `default = ["dev-tools"]`，`dev-tools` 只启用桌面目标下的
  `tools/dev-tools` 挂载 crate，由它给 `rune` 打开 `headless`/`devtools`/`cpu-boot`。
  移动端与 Web 默认构建就不带这些特性；桌面发布打包用 `--no-default-features`
  （`rune-pkg` 每个编译命令都接受）关掉，取证与 `verify` 保持默认开启。
- 平台特性集已按需裁剪（`Cargo.toml` 的 `[target.'cfg(...)'.dependencies]`）：桌面才有
  `desktop-shell`；Web 不用 `web-browser`（避免 SVG 图标集）；`uber-shaders` 必须开启
  （缺它时 Rune b07b195 退回 FlatCore，图片与视频表面等图元被跳过）；移动端与 Web
  默认无 `headless/devtools/cpu-boot`；未使用的 `virtual-list` 特性已从 `rune` 依赖移除。

体积与性能的实测清单见 `docs/size-budget.md`（每次改档或改打包 flag 都要更新那张表）。



## 8. 已知缺口（唯一权威清单）

全部登记在 `docs/platform-matrix.md`（平台能力）与 `docs/gaps.md`（功能缺口），
本文不复述；两者与本节的差异以它们为准并应同步更新。

## 9. 调整计划（按证据排序，未完成项）

度量见 `docs/quality-baseline.txt`（`bash scripts/quality.sh` 可重跑）。当前实测：
`cc_over_10=164`、`dup_ge_080=190`、`dup_ge_090=9`（其中 3 组判定为允许的重复）、
库内 `Result<_, String>` **46** 处、`src/app.rs` **12,271** 行。

顺序原则：先钉行为（测试/golden），再切结构；每个单元一个提交、可独立回滚。

| 单元 | 做什么 | 判据 |
|---|---|---|
| ~~A. 应用层切分~~ **已完成** | `src/app.rs` 12,271 → 986 行；测试体 5,948 行移入 `app/tests.rs`；拆出 config/cast/chatgpt/covers/fonts/translation/dialog_state/state/playback/open_url/update/setup/core 等模块 | app 219 项测试全过、clippy `-D warnings` 干净 |
| B. 复杂函数清零（**进行中，173 个**） | 已清零 5 个 crate：`pholix-js`（`build` 101→≤10，`rsa_impl` 30、`fs_call` 22、`spider::run` 26 全部出榜）、`pholix-remote`（`dispatch_with` 49、`action` 31、`remote_control` 30）、`pholix-jar`（`parse_class` 38）、`pholix-subtitle::translate::retry`（34）、`pholix-server` 的 `mime_for` 28 与 `validate_call` 33。手法固定为三步：按「族」切路由/查表、把逐位校验与结果折返各成一小步、用「一个绑定/一个方法一个小函数」确保新函数本身 ≤10 | 每个 crate `quality.sh` 中该 crate 无 CC>10；剩余 173 个按 `quality.sh` 顶部排序继续，最大 `pholix_live::epg::parse` 33、`pholix_server::local`/`download`、`pholix_spider::plain::xml_result` 26 |
| ~~C. 错误类型化收口~~ **已完成（口径校正）** | 实测 46 处 `Result<_, String>` 中只有 **3 处是 public 签名**：`DohConfig::new` 已改 `DohConfigError`；其余 2 处是 `SettingsState::{finish_test,test_result}` 的待显示文案通道（应用层展示数据，保留 `String`）。另 43 处全是私有辅助函数，其公共接缝早已用类型化错误（`JsError` / `PlatformError` / 25 个 `*Error`） | `cargo clippy -D warnings` + 各 crate 测试；`pholix-net` 34 项通过 |
| ~~D. 重复消除~~ **已完成** | `dup_ge_090` 10 → 4：store 列清单/写语句/历史查询、cast Web 桩、EPG 抓取、字体测试夹具均已收敛；余 4 组为跨域同名匹配与薄委托，保留 | `dryer` ≥0.90 只剩已解释的组 |
| ~~E. 长片语音流式解码~~ **已完成** | `speech_windows` 逐段解码喂同一 `Windows`，内存上界＝「初始化段＋单段」 | `hls_segments_are_streamed_one_at_a_time`（逐段请求、顺序、不预取） |
| ~~F. 音频翻译~~ **已完成（除真机手测）** | `speech::translate` 已串起「解码→24 kHz 分帧→会话→字幕」；播放页新增「音轨翻译」入口与 `Screen::VoiceSubtitle` 面板（目标语言三选一、状态、开始/停止），译文覆盖字幕层；服务按提供方路由取 OpenAI / 自定义 `wss://` | `translate` 回环 WS 端到端（`translate_streams_the_whole_clip_and_returns_captions`）+ 面板与字幕覆盖的 app 测试；带真实 key 的真机手测未做 |
| ~~G. PCM 播放接线~~ **已完成** | `src/pcm.rs` + `src/app/pcm.rs`：直连 HTTP `StreamDecoder`（Range 定位）/ HLS 分段（`EXTINF` 时长）→ `PcmPlayer`（250 ms 环形缓冲 + `EqChain`）；平台播放器系统静音保留画面，进度/暂停/跳转/音量/静音同步；失败与倍速 ≠1x 回退平台音频；`audio_pcm_available()` 读会话就绪，音效面板与音轨翻译入口随之开放 | `pcm` 模块 6 项（Range/直连/HLS/会话）、app 侧 4 项（接管/回退/倍速/源过滤）+ 既有全量测试；真机试听与带 key 翻译手测未做 |
