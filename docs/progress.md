# 实施进度

> 状态变更即更新本文件；证据写命令与产物路径，不写“应该可以”。
> 当前阶段：M0（基建 / 媒体 / 宿主 spike）。

## 执行规则（2026-12-21 用户确认）

- 仅当次变更涉及**多平台兼容或打包**时，提交前跑全平台编译验证（`cargo rune-pkg all --dry-run` + 目标平台构建）。
- 其余改动只跑最小验证：`cargo fmt --check`、`cargo clippy -p <crate> --all-targets -- -D warnings`、相关测试；不跑全 workspace/全平台。
- 提交粒度可放大：一个内聚行为一个提交，不再拆成多行小提交。

## M0 任务表

| # | 任务 | 状态 | 证据 / 备注 |
| --- | --- | --- | --- |
| 0.1 | 根包 + workspace 27 成员 | 完成 | `cargo metadata`；`scripts/arch-check.sh` → `ok (27 crates)` |
| 0.2 | 四入口（桌面 / wasm / Android / iOS） | 完成 | `src/lib.rs`；`cargo build` 通过 |
| 0.3 | `rune.toml` 六平台 + `all` | 完成 | `cargo-rune-pkg all --dry-run` |
| 0.4 | golden 像素回归 | 完成 | `cargo-rune-pkg verify` → `home: 2250 KiB` |
| 0.5 | 媒体自检页（`--scene media`） | 完成 | `cargo test -p pholix-app` 2 passed；`/tmp/pholix-media.png` 960×600；CPU 首帧提示 `degraded GPU-only feature NativeSurface` |
| 0.6 | Android manifest（leanback / 纯 Rust） | 完成 | `dist/android/pholix-app-arm64-v8a.apk` 24 MB；`aapt2 dump xmltree`：`dev.rune.RuneActivity` + `LEANBACK_LAUNCHER` |
| 0.7 | Android arm64 release APK | 完成 | `dist/android/pholix-app-arm64-v8a.apk` |
| 0.8 | Android x86_64 APK + 模拟器出画 | 进行中 | 构建服务 `proc://android-x86`；AVD `Pixel` 已启动（`sys.boot_completed=1`，abi `x86_64`） |
| 0.9 | wasm 构建 + 浏览器首帧 | 未开始 | 需 `wasm32-unknown-unknown`、匹配 `Cargo.lock` 的 `wasm-bindgen-cli` |
| 0.10 | iOS 构建 + 模拟器出画 | 未开始 | 需 `aarch64-apple-ios` / `aarch64-apple-ios-sim`，检查 `packaging/ios/Template` |
| 0.11 | 桌面 GPU 媒体出画 | 待验证 | CPU 无 NativeSurface；需给 rune 加 `metal-backend`/`wgpu-metal-fallback` 后 `RUNE_CPU_FIRST=off --scene media` |

## M0 退出标准对照

- [x] 七平台空壳可打包：配置与入口齐备（Android arm64 实测；其余按目标构建逐项补证据）。
- [ ] RuneEngine 在 Android/iOS/桌面/Web 各出画一次：Android 模拟器进行中，桌面/Web/iOS 待办。

## 下一项

1. 等 `android-x86` 完成，`adb install -r` 到 `Pixel`，`am start` 后用 `adb exec-out screencap -p` 截图，确认首页与 `media` 页非空。
2. wasm：安装 target 与 `wasm-bindgen-cli`（版本对齐 `Cargo.lock` 的 `wasm-bindgen`），跑 `cargo-rune-pkg wasm --release`，用浏览器/静态服务器验证首帧。
3. iOS：补 targets，确认 Template，跑 `cargo-rune-pkg ios` 与模拟器。
4. 桌面 GPU 媒体出画：评估 `metal-backend` feature 的代价，再决定是否加入 workspace 依赖。
5. M0 收口后进入 M1：`pholix-core::model`（bean 7,440 行，A 档）+ `pholix-net` + `pholix-store` + 第一个 `crates/units/<unit>/`。
