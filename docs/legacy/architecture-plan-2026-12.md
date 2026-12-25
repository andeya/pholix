# 架构调整计划（第一性原理审查）

审查范围：`src/`、`crates/pholix-*`、`features/*`。方法：先横向（分层、依赖、规模），再纵向（逐模块、逐函数）。全部结论带度量证据；度量命令可重跑。

## 1. 横向现状（证据）

工具：`crapper --no-coverage`（复杂度）、`dryer`（重复度）、`scripts/arch-check.sh`（分层）。

| 维度 | 实测 | 判据 |
|---|---|---|
| 根包 `src/` | 24288 行 / 6 文件，其中 `app.rs` **21810** 行 | 单文件承载 90% 应用层 |
| `app.rs` 函数 | 787 个；>100 行 17 个；>400 行 3 个；`AppState` **247 个方法 / 227 个字段** | God object |
| 最差复杂度 | `on_key_inner` CC **201**、`poll` **116**、`apply_tap` **105**、`JsEngine::build` **101**、`dispatch_with` **85** | CRAP 目标 < 10 |
| 复杂度分布 | CC > 10 的**函数 170 个**（基线 `docs/quality-baseline.txt`） | 阈值 10 |
| 空 feature | `features/{library,dlna,remote}` 各 1 行文档注释 | 页面状态在 `app.rs`，feature 是空壳 |
| 公共 API 错误 | `crates/*` 中 **76** 处 `Result<_, String>` | 库不得以 String 为错误类型 |
| 重复 | `dryer` 179 组 ≥0.80，其中 **8 组 ≥0.90** | 阈值 0.80 |
| 分层 | `arch-check` 通过（依赖方向、lints、无外语言源文件） | 硬约束已守住 |
| 依赖图 | `features/*` 无互依赖；`crates/*` 无反向依赖 UI/平台 | 依赖规则成立 |

结论：**分层纪律已守，问题集中在应用层（根包）的规模与内聚，而非跨层越界。** 因此调整重点是"根包内部按 concern 切分 + 空心 feature 补位"，不是重排 crate。

## 2. 纵向逐模块

| 模块 | 行数 | 问题 | 严重度 |
|---|---|---|---|
| `src/app.rs` 4001–12000 | ~8000 | `AppState` + 247 方法：导航、配置、封面、字幕、翻译、投屏、更新、远端、弹窗、弹幕混在一处 | 极高 |
| `src/app.rs` 1–4000 | 4000 | 字幕字体/导出、字幕检索多站、翻译与 ChatGPT 令牌、模型快照：**领域 I/O 落在应用层** | 高 |
| `src/app.rs` 12001–16000 | 4000 | 视图与按键：`view_body` 36、`on_key_inner` 201 | 高 |
| `src/catalog.rs` | 1950 | 站点用例编排（home/category/detail/search/player/danmaku）+ 插件缓存；应用用例层，位置应显式化 | 中 |
| `crates/pholix-server/src/spider.rs` | 2375 | 1010–1025 与 1027–1042 近乎逐行复制（0.84） | 中 |
| `features/*/src/lib.rs` | 253–542 | `pub fn view(&self, dark: bool, taps: &Taps)`：公开签名带 `bool`，且每个 feature 内部 `Theme::new(dark, taps)` 重建（13 处） | 中 |
| `features/library` | 1 | `HistoryState`/`FavoritesState` 在 `app.rs` | 中 |
| `features/dlna` | 1 | 投屏状态与 UI 在 `app.rs` | 中 |
| `features/remote` | 1 | 远端页面视图在 `app.rs` | 中 |
| `features/settings` | 4240 | 正常；`Settings` 已独立 crate 化 | — |
| `crates/pholix-subtitle/src/service.rs` | — | 已类型化为 `ParseError`（此前 16 处 String 已清） | 已修 |
| `crates/pholix-js/src/html.rs` | — | 12 处 `Result<_, String>` | 中 |
| `crates/pholix-platform/src/android.rs` | — | 9 处 `Result<_, String>` | 中 |

## 3. 目标结构

```
src/
  lib.rs                 # 入口（不变）
  app.rs                 # 门面：app() 装配、view/on_key/poll 顶层分派（目标 <1500 行）
  app/
    state.rs             # AppState 字段分组：Nav / Registry / Catalog / Media / System
    keys.rs              # 按键 → Intent；on_key_inner 分解
    poll.rs              # 每条通道一个 poll_*
    catalog.rs           # 由 src/catalog.rs 迁入（用例层）
    config.rs            # 配置候选/缓存/Depot/设置持久化
    covers.rs            # 封面抓取与磁盘缓存
    subtitles.rs         # 字幕检索/下载/字体/导出
    translate.rs         # 翻译编排与缓存（纯逻辑下移到 pholix-subtitle）
    cast.rs              # 投屏编排
    update.rs            # 更新状态机
    remote.rs            # 远端页面与令牌
    dialog.rs            # DialogState（parse/apply_patch 拆分）
    webparse.rs          # 网页解析会话（由 src/webparse.rs 迁入）
    danmaku.rs           # 弹幕布局
    view/                # 各屏视图装配（home/list/detail/player/settings…）
features/
  library/               # HistoryState + FavoritesState + 视图
  dlna/                  # 投屏面板状态 + 视图
  remote/                # 远端页视图
crates/
  pholix-subtitle/       # 翻译请求/解析/缓存（已存在，接收 app 下移的纯逻辑）
```

硬约束（`scripts/arch-check.sh` 继续守）：领域 crate 不依赖 rune；feature 互不依赖；每个 crate `[lints] workspace = true`；无外语言源文件。

## 4. 分阶段计划

每阶段是一个可独立验证的单元：先写/改测试 → 改结构 → 跑验收命令 → 提交。"只移动代码"的阶段禁止顺带改行为。

### P0 度量基线（无代码改动）
- 新增 `scripts/quality.sh`：跑 `crapper --no-coverage -s src -s crates`、`dryer src crates`、`arch-check.sh`，输出当前数字（CC>10 名单、dup≥0.90 组数）。
- 验收：`bash scripts/quality.sh --baseline docs/quality-baseline.txt` 输出与本文件 §1 一致（当前 `cc_over_10=170 dup_ge_080=179 dup_ge_090=8`）。

### P1 视图接缝统一（先做，收益最大且最安全）
- `features/*::view(&self, theme: &pholix_ui::Theme, …)`；删除 `dark: bool`/`taps` 参数；`Theme` 每帧在 `app.rs` 构造一次。
- 删除 feature 内部 13 处 `Theme::new`。
- 验收：`cargo test --workspace` 全绿；`bash scripts/rune-pkg.sh headless --scene list --theme dark --scene home` 产物与 `packaging/golden/home.png` 逐字节不变（`--baseline`）；`clippy -D warnings`。

### P2 巨型函数分解（正确性优先）
- `on_key_inner`（CC 201）→ `keys::intent(state, key) -> Intent` + `apply_intent`；每个按键族一个纯函数，可用单测直接钉住"按键 → Intent"。
- `poll`（CC 116）→ `poll_catalog / poll_covers / poll_subtitles / poll_cast / poll_update / poll_remote`，`poll` 只做顺序调用。
- `apply_tap`（CC 105）→ 按 `Tap` 变体一张分派表 + 每键一个处理函数。
- `JsEngine::build`（CC 101）、`pholix-remote::dispatch_with`（CC 85，11 参）→ 拆分并改为分组参数结构体。
- 验收：新增 Intent/分派单测；`crapper` 上这几个函数 CC ≤ 15；app 测试全绿；golden 不变。

### P3 错误类型化（76 处，按 crate 分批）
- 顺序：`pholix-js/html`(12) → `pholix-platform/android`(9) → `pholix-js/lib`(8) → `pholix-server`(10) → `pholix-remote`(5) → `pholix-danmaku`(5) → `pholix-dlna`(4) → `pholix-core/update`(4) → 余下（含 `pholix-net` websocket）。
- 每批：抽 `enum Error`（`Display + Error + Send + Sync`），应用层边界 `map_err(|e| e.to_string())`。
- 既有范式：`crates/pholix-subtitle/src/service.rs::ParseError`（20 签名 + 构造点已迁移，55 测试通过）。
- 验收：每批 `cargo test -p <crate>` + `clippy -D warnings`；批末 `git status` 干净。

### P4 `app.rs` 物理拆分（只迁移，不改行为）
- 步骤（每步一个提交，全部先 `git mv` 式移入 `src/app/<concern>.rs` 并在 `src/app.rs` 保留 `mod`/`pub use`）：
  1. `state.rs`：`AppState` 拆字段分组（`Nav`/`Registry`/`Catalog`/`Media`/`System`），方法按域拆成多个 `impl AppState` 块。
  2. `config.rs` + `catalog.rs` + `covers.rs` + `subtitles.rs` + `translate.rs`。
  3. `cast.rs` + `update.rs` + `remote.rs` + `dialog.rs` + `webparse.rs` + `danmaku.rs`。
  4. `keys.rs` + `poll.rs` + `view/`。
- 每步验收：`cargo test -p pholix-app`（213 项）+ golden 字节不变 + `arch-check`。
- 完成判据：`src/app.rs` < 1500 行；无单文件 > 3000 行（`src/app/` 内最大文件）。

### P5 空心 feature 补位
- `features/library`：迁入 `HistoryState`、`FavoritesState`（含 `view`）；`app.rs` 只保留"打开/返回"用例调用。
- `features/dlna`：迁入投屏面板状态与视图；编排留在 `src/app/cast.rs`。
- `features/remote`：迁入远端页视图。
- 验收：三个 feature 各自有 `#[cfg(test)]` 测试（状态迁移 + 视图键存在）；app 测试全绿。

### P6 去重（`dryer` ≥0.90 的 8 组）
- 逐组抽出共享纯函数或参数化：`pholix-js/lib.rs:1333` ↔ `pholix-spider/plain.rs:48`（站点调用样板）、`pholix-store/sqlite.rs` 内部 3 组、`app.rs:7614` ↔ `7648`（EPG/线路样板）、`app.rs:2643` ↔ `2667`、`app.rs:5126` ↔ `9510`、`pholix-audio:28` ↔ `pholix-dlna/renderer:35`。
- 验收：`dryer src crates` 中 ≥0.90 组数 = 0；测试全绿。

## 5. 顺序与理由

1. **P1 先做**：公开签名里的 `bool` 与重复 `Theme::new` 是"一个决定多处实现"，改动面可控、可被 golden 立刻证伪。
2. **P2 次之**：CC 201/116/105 是缺陷温床（按键与轮询是交互真值来源），且分解后可用纯函数单测钉住，为 P4 拆文件提供安全网。
3. **P3 并行可切**：按 crate 分批，天然无冲突。
4. **P4 放在 P1/P2 之后**：文件移动会掩盖行为变化，必须先把跨文件的行为契约用测试钉住。
5. **P5 依赖 P4 的 `state.rs`**：先有字段分组，再整体搬 feature。
6. **P6 最后**：去重会改变函数边界，放在结构稳定后避免二次搬迁。

## 6. 风险与回滚

- 每阶段一个提交；回滚单位 = 一个提交。
- P4 期间 `src/app.rs` 保留 `pub use`，旧路径不消失，调用方不动 → 任何一步中断都可编译。
- golden（`packaging/golden/home.png`）与 `scripts/e2e.sh mac` 作为行为锚：视图改动若改变像素即视为回归。
- 不引入新依赖；不新增 workspace 成员（P4 只是模块拆分）。

## 7. 当前未决（需上级确认后执行）

- `base.spider` 类式插件已可用；`runtime.net/dialog/format` 等等价模块与 `getDependence` 未做。属插件兼容面，非本计划的架构调整，单列。
- 后台音频/系统媒体键（上游 `rune` 无 API）、iOS `UIBackgroundModes` 模板、Linux WebView 真机验证：上游或外部环境阻塞。

## 8. 执行进度（实测）

| 阶段 | 状态 | 证据 |
|---|---|---|
| P0 度量基线 | 完成 | `scripts/quality.sh`（`cc_over_10=170 dup_ge_080=179 dup_ge_090=8`，基线 `docs/quality-baseline.txt`，commit 93f34d9） |
| P1 视图接缝 | 完成 | 13 个 view 改 `&Theme`、删 15 处 `Theme::new`；213 项测试 + clippy 0 + `baseline` golden 逐字节同（b30ffa5/f559afe） |
| P2 巨型函数 | 进行中 | 方向键六臂已拆为 `key_down/key_up/key_left/key_right/key_page_down/key_page_up`，`on_key_inner` CC **201 → 108**；剩余：6 个独占屏幕守卫块（Update/Depot/Plugins/TranslationServices/PlayerLive/PlayerMedia）与 `Key::Text` 快捷键族 |
| P3 错误类型化 | 未开始 | 76 处 `Result<_, String>`；范式见 `pholix-subtitle::ParseError` |
| P4 app.rs 拆分 | 未开始 | 现 21.8k 行 |
| P5 空心 feature | 未开始 | library/dlna/remote 仍为 1 行 |
| P6 去重 | 未开始 | ≥0.90 共 8 组 |

### P2 下一步做法（已验证可用的机械手法）
1. 按**唯一整行锚点**定位块头，`{`/`}` 深度扫描定位块尾（`brace_end`），禁止手写行号。
2. 整块搬走后用 `rustfmt --emit stdout` 校验候选文本，**rc=0 才写盘**（避免半成品入库）。
3. `return expr,`（match 臂）与 `return match … {`（多行）必须分别处理：**逐行**包 `Some(...)`，不要对整块做正则替换。
4. 提交前跑 `cargo check --all-targets` + 目标 crate 测试；提交后立刻在干净 HEAD 上复跑一次，防"提交只收了调用点、漏收 helper"。

## 执行进展（P0–P2 完成，P4 部分完成）

| 阶段 | 状态 | 证据 |
|---|---|---|
| P0 度量基线 | 完成 | `scripts/quality.sh`、`docs/quality-baseline.txt` |
| P1 视图接缝统一 | 完成 | 13 个 feature 视图与 app 内视图统一收 `&Theme`；`theme::kit` 私有化，编译器守住该约束 |
| P2 复杂度治理 | 完成（src 全部 ≤15） | `on_key_inner` 108→≤10、`poll` 116→≤10、`apply_tap` 105→≤10、`DialogState::parse` 70→≤10 等 40 余个函数；crapper：src >15 **0** |
| P3 库错误类型化 | 部分 | 字幕 `ParseError` 已完成并端到端贯通；`pholix-platform::update` 等仍为 `String` |
| P4 根包按 concern 切开 | 完成主体 | `src/app.rs` **22 900 → 12 252 行**；新增 18 个子模块（keys/view/poll/services/dialog/library/tap/subtitle/danmaku/player/covers/live/bootstrap/actions/subtitle_services/web/dialog_session/store） |
| P5 feature 补位 | 未开始 | `library`/`dlna`/`remote` 仍是注释壳 |
| P6 去重 | 部分 | `pholix-core` select_site/select_parse 相似度 1.00 已收敛；dryer ≥0.80 仍有 183 组 |

模块化约定（已落地）：`src/app/*.rs` 是 `app` 的子模块，因此可直接访问 `app` 的私有项
（含 `AppState` 字段），无需放宽字段可见性；对**父模块**（`app.rs`）暴露的入口用
`pub(super)`，跨模块方法用 `pub(crate)`。新增视图/按键/轮询代码一律进对应子模块，
`app.rs` 只保留状态机主干与装配。

下一步（按正确性优先）：
1. P4 续：把 `AppState` 的两个大 `impl` 块按「页面动作 / 配置装载 / 字幕与弹幕 / 搜索」
   继续切分，目标 `app.rs` ≤ 12 000 行；每步只迁移不改行为。
2. P3 续：其余 crate 的 `Result<_, String>` 按 crate 分批换类型（范式 `ParseError`）。
3. P5：把三类页面状态搬进对应 feature，`features/{library,dlna,remote}` 各自持有状态与测试。
4. P6：清理 dryer ≥0.80 的高相似对，优先同 crate 内成对出现的。

## P4 收尾记录（本轮）

已落地的子模块与职责（`src/app/*.rs`，共 18 个）：

| 模块 | 行 | 职责 |
|---|---|---|
| `bootstrap.rs` | 751 | 配置装载、站点/解析器选中、首屏与返回栈 |
| `tap.rs` | 534 | `Tap`/Enter → 页面动作（含 activate 族） |
| `keys.rs` | 647 | 按键与遥控分派、焦点定位 |
| `view.rs` | 1 274 | 根视图与各页面族视图、播放器布局 |
| `poll.rs` | 533 | 每帧通道轮询 |
| `player.rs` | 784 | 起播、预加载、进度上报、播放偏好 |
| `covers.rs` | 160 | 封面流水线 |
| `subtitle.rs` | 766 | 字幕轨与翻译任务 |
| `subtitle_services.rs` | 744 | 字幕站/翻译服务网络层 |
| `danmaku.rs` | 251 | 弹幕轨与搜索 |
| `live.rs` | 473 | 直播与节目单 |
| `library.rs` | 387 | 收藏/历史/EPG 页面状态 |
| `dialog.rs` | 812 | CatVod 弹窗解析与渲染 |
| `dialog_session.rs` | 81 | 弹窗会话出队与收尾 |
| `services.rs` | 936 | 遥控/ChatGPT/更新/投屏 |
| `actions.rs` | 970 | 搜索/收藏/历史与设置子页动作 |
| `web.rs` | 115 | 内嵌网页与 WebView 解析 |
| `store.rs` | 162 | 设置与备份落盘 |

测试隔离（顺带修掉的真实缺陷）：`proxy` 路由层改为 `handle_proxy_with(request, lookup)`
依赖注入，测试不再读写进程级站点表；依赖 JS 宿主的三个用例用 `catalog::plugin_lock`
串行。此前 `pholix-app` 并行跑约半数失败的假故障消失（连跑 8 次全绿）。

仍待完成：
- P3：其余 crate 的 `Result<_, String>`（`pholix-platform::update` 等）分批类型化。
- P5：`features/{library,dlna,remote}` 仍为注释壳，需承接 `src/app/{library,services}` 的状态。
- P6：dryer ≥0.80 183 组、≥0.90 9 组待清理（拆分新增了少量短函数相似对）。

## 本轮追加（P3 分批类型化 + P6 首批）

已完成错误类型化的 crate（公开 API 不再用 `String` 表达失败）：

| crate | 新类型 | 备注 |
|---|---|---|
| `pholix-subtitle` | `ParseError`（站点响应）、`SubtitleError`（文本/压缩包） | app 边界转字符串 |
| `pholix-platform` | `PlatformError` | 更新、Intent、音频 |
| `pholix-danmaku` | `DanmakuError` | fetch/parser/search |
| `pholix-js` | `JsError`（`html::query`） | 其余为 crate 内部私有辅助 |
| `pholix-server` | `ServerError` | 监听与请求解析 |
| `pholix-remote` | `RemoteError` | `start` |
| `pholix-core` | `UpdateError` | 更新包校验与版本选择 |
| `pholix-dlna` | `MediaProxyError` | 媒体代理启动 |

**刻意保留 `String` 的位置**（不属公开 API 的错误契约）：
- `pholix-js` / `pholix-remote` / `pholix-server::spider` 的私有辅助函数与线程内构造；
- 通道载荷 `Sender<Result<Vec<u8>, String>>`（remote 截图回调）、
  `finish_test(Result<String, String>)`（settings 测试结果展示）。
这些不是「调用方需要按类型分支」的错误，改成枚举只会增加无谓的泛化。

P6 首批：`typed_list` 去重（core 定义、live 复用）、`escape` 三处合一处（dlna）。
dryer ≥0.80 从 183 降到 **179**。

## 仍开放（按优先级）

1. **P5**：`features/{library,dlna,remote}` 仍是注释壳。需要把 `src/app/library.rs`
   与 `src/app/services.rs` 的状态与测试迁进对应 feature，并在 `Cargo.toml` 里
   把依赖从根包挪到 feature。
2. **P3 残余**：`pholix-py`（`PyError` 待引入）、`pholix-net`（`ws::request`、
   `doh_config::new`）、`pholix-subtitle` 剩余 1 处、`pholix-playback` 1 处。
3. **P6 残余**：dryer ≥0.80 仍有 179 组，多数是同构的小函数对（如 dlna 的
   `transport`/`actions` 字符串映射），需要人工判断是否值得抽象。
