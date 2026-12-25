# Pholix 架构（当前实现）

> 本文是**当前架构的权威描述**，替代已执行完毕的计划类文档（历史版本见 `docs/legacy/`）。
> 所有数字为 2026-12-25 实测（`wc -l`、`bash scripts/quality.sh`、`bash scripts/rune-pkg.sh size`），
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
页面层      features/*（每屏的纯视图；只读 AppState 的切片 + Theme）
领域层      crates/pholix-*（22 个 crate，见 §3）
运行时补丁  vendor/（rune-staging、rustpython-host_env，只改 cfg 不改行为）
```

实测规模（`wc -l`）：根包 27,516 行（`src/app.rs` 12,271 + `src/app/` 10,398 + 其它 4,847）；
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
pholix-ui   ───── rune, rune-kit          (Theme/原语/响应式)
pholix-webview ── (trait + HasWindowHandle 适配)
pholix-platform ─ core, net, webview, audio, playback (宿主能力：播放/音频/更新/通知/JNI)
```

注：`pholix-audio` 依赖 `pholix-net`（实时协议走 `ws::WsSession`）与 `pholix-playback`（特效参数）；
它与 `pholix-decode` 之间没有依赖边 —— 两者由根包的 `src/speech.rs` 串起来（解码 → 分窗）。
Web 目标不编译 `pholix-audio/realtime` 与根包的 `speech`。

## 4. 应用层模块图（`src/app/`）

| 文件 | 职责 |
|---|---|
| `app.rs` | 门面：`AppState` 定义、`view`/`on_key`/`poll` 顶层分派、依赖装配 |
| `app/actions.rs` | 播放动作：起播、切线路、上下集、预加载、投屏推送 |
| `app/player.rs` | 播放器状态同步：字幕轨、音轨、进度、弹窗触发 |
| `app/keys.rs` | 按键 → 屏幕/动作分派，快捷键族 |
| `app/tap.rs` | 指针点击 → 屏幕/控件动作 |
| `app/poll.rs` | 每条后台通道的消费（目录、封面、字幕、投屏、更新、遥控、语音） |
| `app/view.rs` | 各屏视图装配、状态页、媒体叠层 |
| `app/dialog.rs` | 对话解析与补丁应用 |
| `app/bootstrap.rs` | 启动：配置候选、Depot、设置加载、首次订阅 |
| `app/services.rs` | 外部服务：遥控、ChatGPT 登录、更新、DLNA |
| `app/store.rs` | 本地持久化：设置、历史、收藏、缓存 |
| `app/subtitle.rs` / `app/subtitle_services.rs` | 字幕检索、下载、字体、导出、翻译编排 |

页面状态在 `features/*` 里只保留纯视图；`features/{dlna,library,remote}` 仍是占位（后续单元）。

## 5. 数据流（端到端）

1. **点播**：`PHOLIX_CONFIG`（本地/远端）→ `pholix-core::config` 解析 → Depot 选择 →
   `src/catalog.rs` 用 `pholix-spider`/插件（JS/PY）取首页/分类/列表/详情 →
   `AppState` 存页面状态 → `features/*` 渲染 → 起播（`rune::Player` 或自解码）。
2. **自解码语音链路**（音频翻译输入侧）：播放地址 → `src/speech.rs` 解析 HLS 主/媒体列表 →
   直连字节或分段拼接 → `pholix-decode::decode_media`（TS 解复用 / 裸 ADTS 规范 / 容器解码）→
   16 kHz 单声道 → `pholix-audio::windows` 分窗 → `pholix-audio::realtime`（OpenAI 实时翻译）。
3. **直播**：`pholix-live` 解析 M3U/TXT → EPG（XMLTV）→ 频道/节目双列表 → 播放。
4. **插件**：`pholix-js`（rquickjs，含 `node:fs`/`node:zlib` 子集）与 `pholix-py`（rustpython 白名单）
   共用同一份 `fl`/`net`/`local` 语义；类式插件按 TV 的 `Spider` 子类规则实例化。
5. **遥控/投屏**：`pholix-server`（HTTP + `/proxy` + 上传 + 调试）→ `pholix-remote`（配对/动作/状态）
   → `AppState` 应用动作；DLNA 由 `pholix-dlna` 提供搜索/控制/媒体代理。
6. **网页解析**：`src/webparse.rs` + `pholix-webview`（wry 子视图，四平台同一 `cfg` 集合）。

## 6. 验证体系

| 层 | 手段 | 现状 |
|---|---|---|
| 单元/行为 | `cargo test --workspace` | 800+ 项，全绿 |
| 分层/风格 | `bash scripts/arch-check.sh`、`clippy -D warnings`、`fmt --check` | 全绿 |
| 复杂度/重复 | `bash scripts/quality.sh`（crapper/dryer） | `cc_over_10=164 dup_ge_080=190 dup_ge_090=9` |
| 像素回归 | `rune-pkg headless --baseline packaging/golden` | `home` 逐字节稳定 |
| 端到端 | `scripts/e2e.sh`（本地语料站点 + 真机/模拟器） | mac 交互链路、android 模拟器、web 构建 |
| 真机 | iOS 模拟器、Android 模拟器、macOS 12.6 实机 | 已跑，证据在 `docs/evidence/` |

## 7. 构建与体积/性能档

`Cargo.toml` 的发布档设计（详见文件内注释）：

- `release`：性能优先。`opt-level = 3`、`lto = "fat"`、`codegen-units = 1`、
  `strip = "symbols"`、`panic = "abort"`、`incremental = false`。桌面/移动默认用它。
- `release-size`：体积优先。继承 `release` 并降到 `opt-level = "s"`，
  `rune-text`/`rune-paint`/`rune-layout`/`rustpython-vm`/`rquickjs` 按包提回 `3`（热路径）。
  适合 `cargo build --profile release-size`（工具链允许选 profile 的目标）。
- Android 打包：`scripts/rune-pkg.sh` 在非 debug 时不加 `--strip=symbols --compress-native-libs`
  就不发车；`rune android` 不接受自定义 profile，体积只能靠这两条 flag + release 档开关。
- Web：`rune-pkg wasm` 固定 `wasm-opt -Oz`（binaryen 缺失时保留未优化产物并报尺寸）。
- 桌面发布关掉开发工具：根包 `default = ["dev-tools"]`，`dev-tools` 才加挂
  `rune/{headless,devtools,cpu-boot}`。发布打包用 `--no-default-features`（`rune-pkg`
  每个编译命令都接受），取证与 `verify` 保持默认开启。
- 平台特性集已按需裁剪（`Cargo.toml` 的 `[target.'cfg(...)'.dependencies]`）：桌面才有
  `desktop-shell`；Web 不用 `web-browser`（避免 SVG 图标与 uber-shaders）；移动端无
  `headless/devtools/cpu-boot`。

体积与性能的实测清单见 `docs/size-budget.md`（每次改档或改打包 flag 都要更新那张表）。



## 8. 已知缺口（唯一权威清单）

全部登记在 `docs/platform-matrix.md`（平台能力）与 `docs/gaps-plan.md`（功能缺口），
本文不复述；两者与本节的差异以它们为准并应同步更新。

## 9. 调整计划（按证据排序，未完成项）

度量见 `docs/quality-baseline.txt`（`bash scripts/quality.sh` 可重跑）。当前实测：
`cc_over_10=164`、`dup_ge_080=190`、`dup_ge_090=9`（其中 3 组判定为允许的重复）、
库内 `Result<_, String>` **46** 处、`src/app.rs` **12,271** 行。

顺序原则：先钉行为（测试/golden），再切结构；每个单元一个提交、可独立回滚。

| 单元 | 做什么 | 判据 |
|---|---|---|
| A. 应用层继续切分 | `src/app.rs` 按 concern 再抽出 `catalog.rs`（由根 `src/catalog.rs` 迁入）、`covers.rs`、`cast.rs`、`update.rs`、`remote.rs`、`danmaku.rs`；`app.rs` 目标 < 1,500 行 | app 219 项测试 + golden 逐字节不变 |
| B. 复杂函数清零 | 剩余 CC > 10 的 164 个函数按 crate 分批：先 `pholix-server`/`pholix-js`/`pholix-remote`（交互真值），每次拆到 CC ≤ 10 并补行为测试 | `crapper` 该 crate 内 CC>10 = 0 |
| C. 错误类型化收口 | 46 处 `Result<_, String>` 按 crate 分批：`js/html`(12) → `js/lib`(8) → `server/spider`(7) → `remote`(7) → 其余 | 每批 `clippy -D warnings` + crate 测试 |
| D. 重复消除 | `dup_ge_090` 余下 6 组逐组抽公共函数；允许的 3 组保留并写明理由 | `dryer` ≥0.90 只剩已解释的组 |
| E. 长片语音流式解码 | `src/speech.rs` 改为按分段喂 `Windows`（不再整段拼接），内存上界与 `MAX_SOURCE_BYTES` 解耦 | 新增流式测试（分段输入 → 与整段一致的分窗序列） |
| F. 音频翻译 UI 接线 | 播放页「语音字幕」：自解码出声（`PcmPlayer` + 平台播放静音）、`realtime` 送流、`caption` 出轨 | 回环协议 + 真机 mac 手测 |
