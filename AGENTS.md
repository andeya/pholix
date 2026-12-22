# Pholix 工程约定

本文件是实施期的硬约束；与 `docs/tv-rust-rewrite-plan.md` 冲突时，以本文件为准，并回改方案。

## 1. 100% Rust

- 本项目自有代码一律 Rust：应用、UI、领域逻辑、插件运行时、平台适配、服务端、测试与脚本均不写 Kotlin/Java/Swift/Objective-C/C++。
- 平台入口只用 Rune 已提供的 Rust API：`rune::android_main!`、`rune::ios::view_app`、`#[wasm_bindgen(start)]`、桌面 `App::run`。
- Android/iOS 的宿主壳来自 Rune 上游与 `rune-pkg` 模板（`dev.rune.RuneActivity`、iOS Template、Info.plist、AndroidManifest）；这些是打包数据/上游资产，不是本项目源码，不复制、不改写成自有代码。
- 平台能力只能通过以下顺序补齐，不允许跳过调研直接写原生代码：
  1. Rune 现有 API 或 feature（先读 pin 住的 rev 源码与 examples）；
  2. Rust crate（crates.io 或 git），优先纯 Rust、可交叉编译、`wasm32` 可用、许可证兼容 GPLv3；
  3. 通过 Rust 的 FFI/JNI 绑定调用系统库（`jni`、`objc2`、`windows` 等），仍由 Rust 代码持有控制流；
  4. 确认无解的缺口写入平台矩阵，给出降级路径，并在 `docs/tv-rust-rewrite-plan.md` 记录原因。
- 不引入需要项目侧编写平台语言胶水的依赖；若某个 crate 要求自写 Kotlin/Swift shim，视为不可用。
- 脚本同样用 Rust 或 shell（`scripts/*.sh` 仅做编排），不新增 Python/Node 工具链。

## 2. Rune 优先的调研义务

- 依赖 Rune 前必须核对 pin `12d3a1cf84400808fc11e4a1e84951d82df16f8c` 的实际 API，不以文档或记忆为准。
- 调研记录写进 PR：候选 crate/API、替代方案、平台覆盖、体积与许可证影响、放弃原因。
- 平台缺口先用 headless 场景验证（`--scene`/`--snap`/`Runtime::new`），再上真机。
- Rune 升级单独 PR，跑完整 golden 与全平台构建；禁止跟业务改动混提。

## 3. 分层与不变量

- 领域 crate（`crates/pholix-*`）禁止依赖 `rune`/`rune-kit`；`rune` 只允许出现在 `pholix-ui`、`pholix-platform`、`features/*` 和根包。
- `features/*` 之间禁止互相依赖；跨 feature 协作走根包的 `AppState` 与 trait。
- JSON/ABI 兼容优先：`Site`/`Flag`/`Episode`/`Vod`/`Result` 的字段名与 TV 一致；改动必须有双向转换与 golden。
- TV 仓库只读；所有 Java 行为证据来自 `oracle/` 副本或 fixtures。
- 单一 lint 来源：`[workspace.lints]` + 成员 `[lints] workspace = true`。

## 4. 质量门禁

- 每个改动按 `rust-port` → `rust-best-practices` → `ub-mode`（Work/Right/Practice）→ `rust-review` 执行。
- 最小门禁（默认）：`cargo fmt --all --check`、`cargo clippy -p <改动 crate> --all-targets -- -D warnings`、改动相关测试、`bash scripts/arch-check.sh`。
- 全平台门禁（仅当变更涉及多平台兼容或打包）：再跑 `cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo rune-pkg verify` 与目标平台构建（`android`/`ios`/`wasm`/桌面）。
- 验证打包用 `debug` 档（缩短编译时间）；只有发布产物才用 `--release`。
- 本地开发/打包统一走 `bash scripts/rune-pkg.sh`（优先 `ander/tools/rune-pkg` 开发构建）；命令与产物见 `docs/rune-pkg.md`，不要直接调用 PATH 上的旧版。
- 提交粒度可放大：一个内聚行为一个提交；提交信息仍写“为什么 / 改了什么 / 怎么证明”。
- 移植 unit 额外跑 `crapper`（CRAP < 10）、`dryer`（相似度 < 0.8）、`mutator`（存活体清零），并在 `PORTING.md` 记录 API/测试映射与有意差异。
- 禁止 `unwrap()`（测试除外）、无 `// SAFETY:` 的 `unsafe`、公开签名中的 `&String`/`&Vec<T>`、只为过借用检查的 `clone()`。
- 提交信息写“为什么 / 改了什么 / 怎么证明”；一个可验证行为一个提交。

## 5. 平台矩阵即承诺

- 七平台（Android TV、Android 手机、iOS、macOS、Windows、Linux、Web）都是一等目标；任一平台缺失必须写进矩阵并给出替代路径。
- 平台专属实现放在 `pholix-platform` 的 Rust 模块（按 `cfg` 编译），不作为独立语言工程。
- 打包契约服从 `rune-pkg`：根包、根 `rune.toml`、`dist/<platform>/`、根 `packaging/`；工具缺口先升级 `rune-pkg`（零第三方依赖）。
