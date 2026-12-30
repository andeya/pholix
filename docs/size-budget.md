# 发布体积与性能预算

> 每次改 `Cargo.toml` 的档位、改 `rune.toml` 的 `[rune-pkg.android]` 打包 flag、或升级主要依赖后，
> 重新跑本页命令并更新数字。命令都可复制重跑。

## 1. 档位与 flag（一个决定一处）

| 目标 | 用哪档 | 额外 flag | 依据 |
|---|---|---|---|
| macOS / Windows / Linux 发布 | `release` | `rune-pkg bundle`（保留默认）；建议加 `--no-default-features` 去掉开发工具 | 桌面交互吃帧率，`opt-level=3 + lto=fat + cgu=1` |
| Android APK | `release`（`rune android` 只认这一档） | `--strip=symbols --compress-native-libs --split-per-abi`（`[rune-pkg.android]` 默认） | 体积主因是 `libpholix.so` 与 dex |
| iOS | `release` | 默认（xcframework 内嵌静态库） | 由 Xcode 侧 strip |
| Web | `release` | `wasm-opt -Oz`（`rune-pkg wasm` 固定） | 浏览器下载体积 |
| 需要更小、能接受峰值性能下降 | `release-size` | `cargo build --profile release-size` | `opt-level="s"`，热路径按包提回 3 |

`Cargo.toml` 的两档定义见文件中 `[profile.release]` / `[profile.release-size]` 的注释。
根包 `default = ["dev-tools"]`：`dev-tools` 才加挂 `rune/{headless,devtools,cpu-boot}`，
发布打包用 `--no-default-features` 关掉，验证与取证保持默认开启。

## 2. 实测（Intel Mac；桌面含 dev-tools 与 release-size 行 2026-12-25，其余行 2026-12-30 补测）

| 产物 | 命令 | 体积 | 备注 |
|---|---|---|---|
| 桌面 release 可执行（含 dev-tools） | `cargo build --release && ls -l target/release/pholix` | **65,903,680 B (62.8 MiB)** | `profile.release`，fat LTO；总构建 38 min（2026-12-25，Rune 升级前读数） |
| 桌面 release 可执行（`--no-default-features`） | `cargo build --release --no-default-features && ls -l target/release/pholix` | **79,530,056 B (75.8 MiB)** | `profile.release` + fat LTO + `strip = "symbols"`，不含 dev-tools；构建 27m53s（2026-12-30 补测） |
| 桌面 `release-size` 可执行（同特性集） | `cargo build --profile release-size && ls -l target/release-size/pholix` | **54,606,464 B (52.1 MiB)** | `opt-level="s"` + 热路径按包提回 3；构建 29 min；**比 release 小 17.1%（−10.8 MiB）** |
| Android arm64-v8a APK（release） | `cargo pkg android --abi arm64-v8a` | **38,122,353 B (36.4 MiB)** | 含 `lib/arm64-v8a/libpholix.so` 78,298,632 B (74.7 MiB，压缩前) 与 `classes.dex` 375,668 B (367 KiB)；fat LTO + R8 + `--strip=symbols --compress-native-libs` |
| Android arm64-v8a APK（debug） | `cargo pkg android --abi arm64-v8a --debug` | 125.5 MB | debug 产物（对照） |
| Android armeabi-v7a APK | 同上 | 96.0 MB | 同上 |
| Web wasm | `cargo pkg wasm`（debug） | 25.2 MB | 同上 |
| Web release wasm | `cargo pkg wasm`（release，wasm-bindgen + `wasm-opt -Oz`） | **21,982,171 B (20.96 MiB)** | `wasm-opt` 前 24,100,261 B（−8%）；`pholix.js` 141,796 B、`snippets` 735,255 B；构建 12m21s（2026-12-30 补测） |
| iOS release zip | `cargo pkg ios` | **111,079,027 B (105.9 MiB)** | 含 `Pholix.xcframework` 317,826,539 B (303.1 MiB，device + simulator 静态库)；`bitcode_strip` 后 `xcodebuild -create-xcframework` + `ditto` zip；构建 29m11s（2026-12-30 补测） |
| `dist/` 汇总 | `cargo pkg size` | ios 735 MB / android 336 MB / mac 132 MB / web 25 MB | 均为当前目录内产物（含 debug） |

## 3. 待测清单（改了档位或 flag 后按行补齐）

| 项 | 命令 | 状态 |
|---|---|---|
| `release-size` 桌面可执行 | `cargo build --profile release-size && ls -l target/release-size/pholix` | ✅ 52.1 MiB（−17.1%） |
| 桌面 release + `--no-default-features` | `cargo build --release --no-default-features && ls -l target/release/pholix` | ✅ 75.8 MiB（2026-12-30） |
| Android **release** APK（arm64） | `cargo pkg android --abi arm64-v8a` | ✅ 36.4 MiB（`libpholix.so` 74.7 MiB + dex 367 KiB，2026-12-30） |
| iOS release zip | `cargo pkg ios` | ✅ 105.9 MiB（xcframework 303.1 MiB，2026-12-30） |
| Web release wasm | `cargo pkg wasm` | ✅ 20.96 MiB（wasm-opt −8%，2026-12-30） |

## 4. 性能侧

- 桌面发布档已开 `lto="fat"` + `codegen-units=1`（每帧布局/绘制在 `rune-text`、`rune-paint`、
  `rune-layout` 内联进调用者），这两项的收益由 `rune-pkg verify` 的首帧数据观察：
  `1 frames at 60 fps, gpu init 0.3 ms, first frame 18.91 ms, layout nodes 19`（headless 基准）。
- `release-size` 档只降体积，不降这三个热 crate 的 `opt-level`（见 Cargo.toml 的按包覆盖）。
- 基准口径：`cargo pkg verify` 的 “frame cpu p99 / over budget” 行；
  改档后与上一行数字比较，出现 `over budget` 即为回退。
