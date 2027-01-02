# Pholix 工程约定

本文件是实施期的硬约束；与 `docs/architecture.md` 冲突时，以本文件为准，并回改文档。

## 1. 100% Rust

- 本项目自有代码一律 Rust：应用、UI、领域逻辑、插件运行时、平台适配、服务端、测试与脚本均不写 Kotlin/Java/Swift/Objective-C/C++。
- 平台入口只用 Rune 已提供的 Rust API：`rune::android_main!`、`rune::ios::view_app`、`#[wasm_bindgen(start)]`、桌面 `App::run`。
- Android/iOS 的宿主壳来自 Rune 上游与 `rune-dist` 模板（`dev.rune.RuneActivity`、iOS Template、Info.plist、AndroidManifest）；这些是打包数据/上游资产，不是本项目源码，不复制、不改写成自有代码。
- 平台能力只能通过以下顺序补齐，不允许跳过调研直接写原生代码：
  1. Rune 现有 API 或 feature（先读 pin 住的 rev 源码与 examples）；
  2. Rust crate（crates.io 或 git），优先纯 Rust、可交叉编译、`wasm32` 可用、许可证兼容 GPLv3；
  3. 通过 Rust 的 FFI/JNI 绑定调用系统库（`jni`、`objc2`、`windows` 等），仍由 Rust 代码持有控制流；
  4. 确认无解的缺口写入平台矩阵，给出降级路径，并在 `docs/gaps.md` 记录原因。
- 不引入需要项目侧编写平台语言胶水的依赖；若某个 crate 要求自写 Kotlin/Swift shim，视为不可用。
  例外（2026-12-27 用户确认）：Android 上 wry 需要的最小 Kotlin 胶水可以接受，统一放在 `packaging/android/kotlin/`（WebView 子类、IPC 桥与 Activity 覆盖层），只做视图挂载与 JNI 转发，业务逻辑仍在 Rust。
- 脚本同样用 Rust 或 shell（`scripts/*.sh` 仅做编排），不新增 Python/Node 工具链。

## 2. Rune 优先的调研义务

- 依赖 Rune 前必须核对 `Cargo.toml` 当前 pin 的 `anomalyco/rune` rev 的实际 API，不以文档或记忆为准。
- 调研记录写进 PR：候选 crate/API、替代方案、平台覆盖、体积与许可证影响、放弃原因。
- 平台缺口先用 headless 场景验证（`--scene`/`--snap`/`Runtime::new`），再上真机。
- Rune 升级单独 PR，跑完整 golden 与全平台构建；禁止跟业务改动混提。

## 3. 分层与不变量

- 领域 crate（`crates/pholix-*`）禁止依赖 `rune`/`rune-kit`；`rune` 只允许出现在 `pholix-ui`、`pholix-platform`、`features/*` 和根包。
- `features/*` 之间禁止互相依赖；跨 feature 协作走根包的 `AppState` 与 trait。
- JSON/ABI 兼容优先：`Site`/`Flag`/`Episode`/`Vod`/`Result` 的字段名保持插件与备份协议兼容；改动必须有双向转换与 golden。
- 单一 lint 来源：`[workspace.lints]` + 成员 `[lints] workspace = true`。

## 4. 质量门禁

- 每个改动先写或补齐行为测试，再实现；保持最小改动与可读性，复用现有抽象。
- 最小门禁（默认）：`cargo fmt --all --check`、`cargo clippy -p <改动 crate> --all-targets -- -D warnings`、改动相关测试、`bash scripts/arch-check.sh`。
- 全平台门禁（仅当变更涉及多平台兼容或打包）：再跑 `cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo rune-dist verify` 与目标平台构建（`android`/`ios`/`wasm`/桌面）。
- Android 的预编译 dex（CatVod 宿主 API、站点依赖库）由 `rune.toml` 的 `[rune-dist.android] dex` 声明，`cargo dist android` 构建后自动注入 APK（`classes2.dex`、`classes3.dex`…）并用同一把钥匙重签，不需要额外步骤。
- 验证打包用 `debug` 档（缩短编译时间）；只有发布产物才用 `--release`。
- 本地开发/打包统一走 `cargo dist <command>`（`.cargo/config.toml` 的 `dist` 别名转发到安装好的 `cargo rune-dist`，工具源码在同级目录 `../rune-dist`）；命令与产物见 `docs/rune-dist.md`，不要直接调用 PATH 上的旧版。
- 禁止 `unwrap()`（测试除外）、无 `// SAFETY:` 的 `unsafe`、公开签名中的 `&String`/`&Vec<T>`、只为过借用检查的 `clone()`。
- 提交信息写“为什么 / 改了什么 / 怎么证明”；一个可验证行为一个提交。

## 5. 平台矩阵即承诺

- 七平台（Android TV、Android 手机、iOS、macOS、Windows、Linux、Web）都是一等目标；任一平台缺失必须写进矩阵并给出替代路径。
- 平台专属实现放在 `pholix-platform` 的 Rust 模块（按 `cfg` 编译），不作为独立语言工程。
- 打包契约服从 `rune-dist`：根包、根 `rune.toml`、`dist/<platform>/`、根 `packaging/`；工具缺口先升级 `rune-dist`（零第三方依赖）。

## 6. 只保留最终态（不做版本兼容）

- 项目处于开发早期，不对任何历史版本做兼容保证：不写旧数据迁移、旧字段别名、旧协议分支、双写或旧行为开关，一切功能追求最佳，只保留最终态实现。
- 破坏性调整直接修改当前格式/协议/字段，并同步更新 fixtures、测试与 `docs/architecture.md`/`docs/gaps.md`。
- 例外：插件、备份与遥控协议兼容是产品能力本身（`Site`/`Flag`/`Episode`/`Vod`/`Result` 字段、备份/同步 JSON、远端 `/action`、既有备份文件名识别等），不属于旧版本兼容，必须保持。
- 审查或改代码时发现 pholix 自身的旧版本兼容代码（旧字段读取、旧数据迁移、旧路径/旧格式回退等）直接删除，不留迁移函数。
