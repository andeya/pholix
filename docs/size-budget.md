# 发布体积与性能预算

> 每次改 `Cargo.toml` 的档位、改 `rune.toml` 的 `[rune-dist.android]` 打包 flag、或升级主要依赖后，
> 重新跑本页命令并更新数字。命令都可复制重跑。

## 1. 档位与 flag（一个决定一处）

| 目标 | 用哪档 | 额外 flag | 依据 |
|---|---|---|---|
| macOS / Windows / Linux 发布 | `release` | `rune-dist bundle`（保留默认）；建议加 `--no-default-features` 去掉开发工具 | `opt-level="z"` 体积优先 + `lto="fat"` + `cgu=1`，热路径按包提回 3 |
| Android APK | `release`（`rune android` 只认这一档） | `--strip=symbols --compress-native-libs --split-per-abi`（`[rune-dist.android]` 默认） | 体积主因是 `libpholix.so` 与 dex |
| iOS | `release` | 默认（xcframework 内嵌静态库） | 由 Xcode 侧 strip |
| Web | `release` | `wasm-opt -Oz`（`rune-dist wasm` 固定） | 浏览器下载体积 |

`Cargo.toml` 只保留一档 `[profile.release]`：`opt-level = "z"` 体积优先，热路径靠文件内的
`[profile.release.package.*]` 按包提回 `opt-level = 3`（见文件内注释）。原 `release-size`
档已删除（2026-12-30）：`release` 本身就是体积档，不再需要两档并存。
根包 `default = ["dev-tools"]`：`dev-tools` 才加挂 `rune/{headless,devtools,cpu-boot}`，
发布打包用 `--no-default-features` 关掉，验证与取证保持默认开启。

## 2. 实测（Intel Mac；2026-12-30 体积档 `opt-level="z"` 读数）

| 产物 | 命令 | 体积 | 备注 |
|---|---|---|---|
| 桌面 release 可执行（含 dev-tools） | `cargo build --release && ls -l target/release/pholix` | **60,536,688 B (57.7 MiB)** | `profile.release`（`z` + 热路径 3），fat LTO；构建 15m08s；优化前读数 65,903,680 B (62.8 MiB)（2026-12-25，Rune 升级前，`opt-level=3`，非严格同基线） |
| 桌面 release 可执行（`--no-default-features`） | `cargo build --release --no-default-features && ls -l target/release/pholix` | **59,431,568 B (56.7 MiB)** | 比优化前 79,530,056 B (75.8 MiB) 小 **25.3%（−19.2 MiB）**；构建 21m08s |
| Android arm64-v8a APK（release） | `cargo dist android --abi arm64-v8a` | **33,137,521 B (31.6 MiB)** | 含 `lib/arm64-v8a/libpholix.so` 67,432,216 B (64.3 MiB，压缩前) 与 `classes.dex` 375,668 B (367 KiB)；比优化前 38,122,353 B (36.4 MiB) 小 **13.1%**（`libpholix.so` 74.7→64.3 MiB，−13.9%）；fat LTO + R8 + `--strip=symbols --compress-native-libs`；构建 22m05s |
| Android arm64-v8a APK（debug） | `cargo dist android --abi arm64-v8a --debug` | 125.5 MB | debug 产物（对照） |
| Android armeabi-v7a APK | 同上 | 96.0 MB | 同上 |
| Web wasm | `cargo dist wasm`（debug） | 25.2 MB | 同上 |
| Web release wasm | `cargo dist wasm`（release，wasm-bindgen + `wasm-opt -Oz`） | **16,201,722 B (15.45 MiB)** | `wasm-opt` 前 18,103,408 B (−10.5%)；`pholix.js` 141,799 B、`snippets` 735,255 B；比优化前 21,982,171 B (20.96 MiB) 小 **26.3%（−5.51 MiB）**；构建 4m03s |
| iOS release zip | `cargo dist ios` | **105,193,876 B (100.3 MiB)** | 含 `Pholix.xcframework` 360,783,699 B (344.1 MiB)；`bitcode_strip -r` 后再 `strip -x` 裁掉局部符号（静态库 201.7→180.4 MB，−10.6%）；zip 比优化前 111,079,027 B (105.9 MiB) 小 **5.3%**；`xcodebuild -create-xcframework` + `ditto` zip；构建 11m56s |
| `dist/` 汇总 | `cargo dist size` | ios 735 MB / android 336 MB / mac 132 MB / web 25 MB | 均为当前目录内产物（含 debug） |

**优化前基线（2026-12-30 补测，旧 `opt-level=3` 发布档）**：桌面 `--no-default-features`
79,530,056 B (75.8 MiB)、Android arm64 APK 38,122,353 B (36.4 MiB，
`libpholix.so` 78,298,632 B / 74.7 MiB)、Web wasm 21,982,171 B (20.96 MiB)、
iOS release zip 111,079,027 B (105.9 MiB，xcframework 317,826,539 B / 303.1 MiB)。
旧 `release-size` 档（`opt-level="s"`，2026-12-25 含 dev-tools 读数 54,606,464 B / 52.1 MiB）
已删除，不再作为档位维护。

## 3. 待测清单（改了档位或 flag 后按行补齐）

| 项 | 命令 | 状态 |
|---|---|---|
| 桌面 release（含 dev-tools） | `cargo build --release && ls -l target/release/pholix` | ✅ 57.7 MiB（2026-12-30） |
| 桌面 release + `--no-default-features` | `cargo build --release --no-default-features && ls -l target/release/pholix` | ✅ 56.7 MiB（−25.3%，2026-12-30） |
| Android **release** APK（arm64） | `cargo dist android --abi arm64-v8a` | ✅ 31.6 MiB（`libpholix.so` 64.3 MiB + dex 367 KiB，2026-12-30） |
| iOS release zip | `cargo dist ios` | ✅ 100.3 MiB（xcframework 344.1 MiB，2026-12-30） |
| Web release wasm | `cargo dist wasm` | ✅ 15.45 MiB（wasm-opt −10.5%，2026-12-30） |

## 4. 性能侧

- 发布档已开 `lto="fat"` + `codegen-units=1`（每帧布局/绘制在 `rune-text`、`rune-paint`、
  `rune-layout` 内联进调用者），这两项的收益由 `rune-dist verify` 的首帧数据观察：
  `1 frames at 60 fps, gpu init 0.3 ms, first frame 18.91 ms, layout nodes 19`（headless 基准）。
- `opt-level="z"` 只降体积，不降热 crate 的 `opt-level`（`rune-text`/`rune-paint`/`rune-layout`/
  `rustpython-vm`/`rquickjs` 按包提回 `3`，见 `Cargo.toml` 的按包覆盖）。
- 基准口径：`cargo dist verify` 的 “frame cpu p99 / over budget” 行；
  改档后与上一行数字比较，出现 `over budget` 即为回退。
