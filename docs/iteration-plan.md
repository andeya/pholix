# Pholix v1.0 迭代计划（Jobs 视角 · v4）

> 2026-12-27。承接 `docs/iteration-prd.md`（v3 差距审查）与 `docs/evidence/` 第十六、十七轮。
> 当前自评 83 分（功能 84 / 设计 87 / 交互 79）。目标：三周内到 90 分并满足 G1–G8，否则砍平台后发布。

## 0. 一句话

骨架、页面、遥控路径都立住了，**缺的全是证据和发布工程**。接下来三周不再加功能，只做两件事：
把七平台真机证据拿到手，把发布流程跑通。任何一天的工作如果不能变成一条可复查的证据（截图、录屏、指标行、
产物哈希），就不做。

**北极星**：10 秒内开始播放成功率 ≥ 90%（`first_play_ms ≤ 10000` / 全部播放会话，真机或新宿主数据）。
**及格线**：七平台都能装、能开、能播一部真实内容；任一平台拿不出证据，就从 v1.0 平台清单里划掉，不用模拟器数据凑。

## 1. 先砍：v1.0 不做清单

砍掉不是删除代码，是从发布版界面与文档里拿掉，写进「已知限制」：

| 砍掉 | 原因 | 处理 |
| --- | --- | --- |
| DRM、多音轨、Android Auto | 上游 Rune 无接口 | 写进「已知限制」 |
| Android 后台 Service / 通知栏控制 | 需要 Java 胶水，违反 100% Rust 约束 | 降级为「退到后台即暂停」的用户可见说明 |
| iOS 后台音频 | 宿主模板缺 `UIBackgroundModes` | 同上 |
| 第三方应用式 Hero 主推、动效 | 糖霜，不是蛋糕 | v1.0 后再说 |
| 网页遥控新增功能 | 已有能力默认关闭 | 只做安全审计，不加功能 |

### 不砍：Node 与 Jar 走进程内 Rust 方案（R&D 轨道）

用户明确要求 Node 与 Jar 都不砍、都不起外部进程。两条轨道与第 1、2 周并行，目标是「进程内运行真实社区插件」。

| # | 任务 | 方案（已核对的 Rust 社区候选） | 证据 | 退出条件 |
| --- | --- | --- | --- | --- |
| J1 | Jar/DEX 进程内宿主 | `dexvm 0.2.1`（Apache-2.0，纯 Rust DEX VM，可嵌入，无 JVM/无子进程；对比过 `ristretto_vm`/`rusty-jvm`/`jvm`，见 §2.6）：`default-features = false`，用 `Context::register_natives` 注册CatVod宿主原生表 | 原型：`target/dexvm-spike` 用 javac + d8 生成CatVod风格 DEX（`com.github.catvod.crawler.Spider` + `Demo.homeContent/categoryContent`），dexvm 在进程内调用返回预期 JSON | 真实社区 `csp_*` jar 的 `homeContent` 能在 headless 跑通 |
| J2 | CatVod宿主 shim | 在 `pholix-jar` 注册原生表：`com.github.catvod.crawler.Spider` 基类、`OkHttp`/`OkHttpClient`/`Request`/`Response` → `pholix-net`、`org.json.JSONObject/JSONArray` → `serde_json`、`android.util.Base64`、`android.text.TextUtils`、`android.util.Log`、`java.net.URLEncoder`、`com.github.catvod.utils.Json` | 单测 + 真实站点探测 | 0821 里未加 native Guard 的 `csp_*` 站点可分类/详情/搜索/播放 |
| N1 | Node 站点协议进程内桥 | 不引入 Node 进程：用现有 `rquickjs` 直接执行 `node:` 站点 bundle（`index.js`），在 `pholix-node` 补 `node:http`（内存内 `createServer` → 直接分派到 Rust 路由，不开端口）、`node:fs` 写操作、`node:stream`、`node:crypto`、`node:buffer`、`node:url`、`node:os`、`node:process`、`node:timers`；由 `pholix-js` 的 `NodeSpider` 适配 `/home`、`/category`、`/search`、`/play` 到 `Spider` trait | 单测 + 一份真实 `node:` 站点 bundle 的 headless 调用 | `node:` 站点在进程内完成首页/分类/详情/搜索 |
| N2 | 兜底评估（已完成选型） | 若 `node:` bundle 被 QuickJS 垫片挡住：`deno_core 0.415` + `deno_node 0.200`（MIT，V8 进程内，接近完整 `node:`）作桌面/Android 兜底；rusty_v8 不支持 iOS，wasm 无。Bun 1.4/1.5 已是 Rust 但为单二进制、无嵌入 API、无 iOS/wasm、JSC LGPL 静态链接，不选 | 选型表见 `docs/runtimes.md` §2.6 | 需要时再启用兜底并记录体积/构建代价 |

已知边界（写进「已知限制」）：0821 的 `fan.txt` 带 Android native Guard（`ftyguard_v7/v8.so` + `.guard` + `DexNative`），
纯 Rust 进程内无法加载 ARM `.so`，这类加密 jar 仍按能力过滤；未加密的 `csp_*` jar 走 J1/J2。

## 2. 三个阶段与退出条件

### 第 1 周：拿证据（P0，不做完不进下一阶段）

| # | 任务 | 怎么做 | 证据 | 退出条件 |
| --- | --- | --- | --- | --- |
| E1 | Android TV AVD 全路径 | 新建 TV 1080p AVD，装 x86_64 debug APK，遥控器键事件走「首页→搜索→详情→播放→更多设置→选集→字幕→返回」 | 录屏 + 截图存入 `docs/evidence/release-1.0/tv-*.png` | 全路径无卡点；播放页遥控菜单可达全部控制 |
| E2 | macOS 13 真机 10 条真实片源 | Intel 与 Apple Silicon 各一台（或先 Intel 一台），每条记录 `first_play_ms` | `metrics.jsonl` 汇总表 + 播放中控制坞截图 | ≥ 10 条，10 秒达标率 ≥ 90%，3 分钟无崩溃 |
| E3 | Android 手机真机 | Pixel 真机（AVD 只做冒烟，不计入门禁）10 条片源 + 横屏/安全区/返回手势 | 同上 + 横屏截图 | 同上；系统返回键逐层正确 |
| E4 | iOS 16+ | 本机宿主已是 macOS 13，先跑 16.2 模拟器复测；真机签名后再补 | 首页→详情→播放截图 | 模拟器能出画则记「模拟器通过」，真机另行补证 |
| E5 | Windows / Linux | 各一台机器跑 debug 包首屏 + 播放 | 截图 + `first_play_ms` 行 | 首屏与起播各一条证据 |
| E6 | Web 全链路 | Chrome/Safari：首页→搜索→播放→设置；PWA 离线策略 | 浏览器录屏 + console 无错误 | 播放出画；刷新后状态保留 |
| E7 | Jar/Node 进程内原型 | J1 原型已在 `target/dexvm-spike` 跑通；本周把真实社区 `csp_*` jar 与一份 `node:` bundle 在 headless 跑通（J2/N1） | 测试输出 + `docs/runtimes.md` 记录 | 至少一个真实 Jar 站与一个 Node 站能出结果，否则记录阻塞点 |

**退出条件**：E1–E7 每项都有产物路径写进 `docs/evidence/`；缺证据的平台写进「不发布平台」清单。

### 第 2 周：发布工程（P0）

| # | 任务 | 怎么做 | 证据 | 退出条件 |
| --- | --- | --- | --- | --- |
| R1 | 版本号 1.0.0 | `bash scripts/rune-pkg.sh version 1.0.0` 同步各平台清单与根包 | `git diff` + `rune-pkg version` | 全平台清单一致 |
| R2 | release CI 打包 | GitHub Actions：mac / linux / windows / wasm 产物，tag 触发；android 用 `rune-pkg android --release` | Actions 运行链接 + 产物校验和 | 一条 tag 能产出全部资产，资产名与 `update_asset()` 一致 |
| R3 | 签名与公证 | macOS Developer ID + notarytool；Android 发布 keystore；iOS 描述文件 | `codesign -dv` / `apksigner verify` 输出 | 安装包无「未验证开发者」提示 |
| R4 | 更新器端到端 | 本地起一个 release 服务，旧版本检测→下载→校验→安装 | 录屏 + `updates/` 产物 | 从 0.9.x 升到 1.0.0 成功一次 |
| R5 | 默认源健康 | 内置双源 + 失败自动切备选；启动日志记录当前源与可用站点数 | 7 天观察表 | 连续 7 天可用率 ≥ 95%，失败能自动切换 |
| R6 | 许可与发布说明 | 应用内「开源许可」已上线；补 `docs/release-notes-1.0.0.md` 与第三方许可清单 | 文件路径 | G8 通过 |

**退出条件**：G1/G6/G7/G8 全绿；R5 的 7 天观察可与第 1 周并行启动。

### 第 3 周：体验收口与 RC（P1）

| # | 任务 | 怎么做 | 证据 | 退出条件 |
| --- | --- | --- | --- | --- |
| U1 | 设置「内容源」拆页 | 拆成「内容源」（片源/配置/直播）与「字幕与翻译源」（字幕站点/密钥/翻译服务/弹幕库） | headless `settings-group` 新截图 | 每组只放一类东西，唯一性测试更新 |
| U2 | 插件管理页去开发者视角 | 错误摘要已人话；源码 URL 收进「详情」行；缓存大小用用户语言 | `plugins` 场景截图 | 普通用户能看懂每行在说什么 |
| U3 | EPG 已结束弱化 | 已结束行降低不透明度，当前直播行强调 | `epg` 场景截图 | 视觉层级一眼可辨 |
| U4 | 指标可见 | 设置 → 通用 增加「播放统计」子页：近 7 天首播 P50/P90、成功率 | 截图 + 单测 | 用户与验收者不翻文件也能读数 |
| U5 | 30+ 场景回归 | 全部场景深/浅两套重拍，布局树 `warnings: []` | `docs/evidence/accept-final/` | 0 告警，golden 一致 |

**退出条件**：G3/G4/G5 通过；所有 headless 场景 `warnings: []`；自评 ≥ 90。

## 3. 与发布门禁 G1–G8 的对应

| 门禁 | 落在哪一周 | 判定 |
| --- | --- | --- |
| G1 七平台产物 1.0.0、CI 可复现 | 第 2 周 R1/R2 | tag 构建全绿 |
| G2 每平台 ≥ 10 条真实播放记录 | 第 1 周 E2–E5 | `metrics.jsonl` 汇总 |
| G3 TV 录屏、手机横屏/安全区、Web 全路径 | 第 1 周 E1/E3/E6 + 第 3 周 U5 | 证据文件 |
| G4 断网/失效源/全部失败三路径 | 第 1 周随真机走查 | 三张截图 |
| G5 破坏性操作二次确认、遥控默认关闭 | 已有（清空/删除/恢复确认、remote 默认关） | 回归测试 |
| G6 fmt/clippy/test/arch-check/verify | 每轮门禁 | 全绿 |
| G7 指标落盘可读 | 第 2 周 R6 + 第 3 周 U4 | 调试页可读 |
| G8 发布说明、GPL、已知降级 | 第 2 周 R6 | 文档与许可页 |

## 4. 每周节奏

- 周一：更新本表状态与 `docs/evidence/`，只留三件本周必须闭环的事。
- 周三：中期检查，证据没产出的任务当场降级或改做法。
- 周五：跑完整门禁；未达标项写清阻塞原因与下一步，不带病进入下一周。
- 任何一天不新增功能；要加功能，先删掉清单里等量的一项。

## 5. 风险与应对

- **没有 TV AVD 与真机**：第 1 周第一天先建 AVD；仍不可用则 v1.0 不发布 Android TV，在平台矩阵与发布说明里写清楚。
- **Windows/Linux 机器不可得**：用 CI runner 跑 headless 截图 + 一条 `first_play_ms` 记录替代，达不到就算不发布该平台。
- **iOS 模拟器仍崩（Rune 上游）**：记为上游阻塞，v1.0 不发布 iOS，不拿「代码完成」当证据。
- **默认源失效**：R5 的 7 天观察与失败切换并行，观察不达标就换备选源并重新计时。
- **Jar/Node 进程内方案受阻**：J1 已在本机验证 dexvm 能跑CatVod风格 DEX；风险在社区 jar 的 Android/OkHttp 依赖面。
  若 J2 的 shim 覆盖不了某类 jar，按 jar 逐个记录缺的类，不整类回退；Node 若垫片覆盖不了 bundle，再评估 N2。
- **dexvm 的 wasm32 编译**：`dexvm` 依赖的 `zip 8.6` 默认特性拉入 C 依赖 `zstd-sys`，wasm32 编译失败；原生端不受影响。
  Web 端 Jar 站点先保持「当前平台不支持」提示，后续给 dexvm 提 PR 关 `zip` 默认特性或 vendor 补丁。
