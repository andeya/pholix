# rune-dist 本地开发与打包

打包工具是独立仓库 [rune-dist](https://github.com/andeya/rune-dist)。本仓的 `dist*` 别名直接运行
**同级的工具检出**（改工具源码后下一次调用自动重编，不用重新安装），新拉取代码先克隆一份：

```sh
git clone https://github.com/andeya/rune-dist.git ../rune-dist
cargo dist --version
cargo dist doctor --strict
```

不想检出工具源码：`cargo install cargo-rune-dist`，并把 `.cargo/config.toml` 里的
`dist = "run -q --manifest-path ../rune-dist/Cargo.toml -- rune-dist"` 改成 `dist = "rune-dist"`
（其余 `dist-*` 同理）。

`dist-mac`、`dist-android`、`dist-verify` 等只是 `cargo dist <args>` 的简写
（`pkg-mac = pkg mac --dmg`），覆盖打包与维护、dev / headless / inspect、android run /
ios run；所有平台逻辑都在 rune-dist 内。

## 命令分工

| 命令 | 用途 | 关键产物/说明 |
| --- | --- | --- |
| `dev [--inspect]` | 宿主机热开发（`rune dev`） | 会话在 `target/dev/sessions/`；`--inspect` 用 `target/dev/inspect.sock`，不是 TCP |
| `headless [--scene NAME…] [--theme] [--size] [--list] [--baseline DIR]` | 离屏渲染每个场景的 PNG + 布局树 | 默认场景/尺寸取 `[rune-dist.verify]`；产物 `target/dev/headless/<scene>-<theme>.{png,json}`；`--baseline` 逐字节比较，任一点差异即失败 |
| `inspect <subcommand>` | 查询运行中的 `rune dev` 会话 | 配合 `dev --inspect` |
| `android [--abi ABI] [--debug]` | 只打 APK | `dist/android/*.apk`；debug 档用 `--debug` |
| `android run [--device ID] [--avd NAME] [--inspect] [--logs] [--watch]` | 构建、安装并启动 | 默认 debug；单设备可省略 `--device`；`--logs` 前台 `adb logcat -s Rune` |
| `ios [run]` | 静态库 + Xcode 模板；`run` 起模拟器 | 需要 macOS 与 iOS targets |
| `wasm` | wasm-bindgen 包 | `dist/web/`；`-F/--features` 原样转给 `cargo build` |
| `verify [--bless]` | `cargo test --workspace` + 全部 verify 场景截图 | golden 在 `[rune-dist.verify] golden`；`--bless` 重写 golden；小于 5KB 视为空白失败；只接受 debug |
| `size` | 只读报告 release profile 与所有产物大小 | 默认读 `dist/` |
| `doctor [--strict]` | 外部工具预检（SDK/NDK/JDK/targets/zig/xwin） | 只读；`--strict` 缺项退出非零 |
| `version [X.Y.Z]` | 查询/同步各平台清单版本 | 可 `--dry-run` |
| `icons` | 由 `assets/icon-1024.png` 重建平台图标（macOS/Windows/Android/iOS + `assets/icon-256.png`） | 需要 macOS；Web `icon-192/512` 用 `sips` 同步，改图标后需重建 `dist/` 各平台产物 |

`all/mac/windows/linux/android/ios/wasm` 默认 release，`--debug` 切换；`dev`、
`android run`/`ios run` 支持 `--screenshot PNG [--settle 秒]` 在每次启动后抓取渲染结果（Android 用 `adb exec-out screencap -p`，iOS 用 `simctl io … screenshot`）。
`Cargo.lock` 含 `bindgen` 时，Android/iOS 构建自动补 `LIBCLANG_PATH` 与目标 sysroot 的 `BINDGEN_EXTRA_CLANG_ARGS`（Android 按 `minSdkVersion` 与正确的 armv7 头目录名生成）；已导出的环境变量优先。
`android run`、`ios run`、`headless` 默认 debug。所有会写盘或编译的命令都支持
`--dry-run`；编译类命令支持 `-F/--features` 与 `--no-default-features`。

## 必备 rustup target 与 Windows 交叉工具链

- 每个平台都要求对应的 rustup target 已安装；`cargo dist doctor --strict` 逐项列出，
  `android build` 在编译前也会逐个 ABI 校验（缺一个 ABI 的目标会在任何编译前报
  `Missing Rust target <triple> for ABI <abi>: run rustup target add <triple>`，而不是
  等前面的 ABI 编译完才报 E0463）。Android 的 `[android] abis` 需要
  `aarch64-linux-android`（arm64-v8a）、`armv7-linux-androideabi`（armeabi-v7a）；
  Windows 交叉需要 `x86_64-pc-windows-msvc`；Web 需要 `wasm32-unknown-unknown`；
  iOS 需要 `aarch64-apple-ios` 与 `aarch64-apple-ios-sim`。
- Windows 在 macOS/Linux 上交叉（`cargo xwin`）时，ring 等 C 依赖的 cc 构建需要 `llvm-ar`
  归档 COFF 对象；rune-dist 自动发现（已导出的 `AR_x86_64_pc_windows_msvc`/`AR` → PATH 上的
  裸 `llvm-ar` → rustup 工具链自带的 `<toolchain>/lib/rustlib/<host>/bin/llvm-ar`），
  无需手动导出。
- Windows 资源内嵌由 rune-dist 在构建期完成（`win_res` 零依赖生成器，格式同上游
  `rune-update::win_install::resources`）：每次 `pkg windows` 构建前按 `packaging/windows/`
  的 manifest/ico 生成 `.res`（图标逐帧用自己的序号 1..n，组图标/manifest 为 1），再用
  `cargo (xwin) rustc --bin <bin> -- -C link-arg=<bin>.res` 只注入最终 bin 的链接，exe 在
  链接期带上 RT_GROUP_ICON/RT_MANIFEST，通过 `check_windows_bin` 的字节比对。`.res` 不能
  放进全局 `RUSTFLAGS`：依赖产出的 cdylib（如 rten）也会被链接进去，lld-link 报重复资源；
  项目 `.cargo/config.toml` 的 rustflags（如 `+crt-static`）照常生效。`llvm-ar` 自动发现
  （env → PATH → rustup 工具链自带）。`pkg windows` 总是跑 cargo 构建（cargo 判新鲜度），
  exe 在但依赖已变时也会重编译。根包不自带 build.rs / pholix-winres。
- 应用侧的 Windows 安装形态（`src/app/windows.rs`）：
  - 窗口/任务栏/Alt+Tab 图标取 exe 内嵌的图标组 1（`rune::set_app_icon_resource(1)`）；
    Rune 不会自动读 exe 图标，不调用就退回系统默认图标。
  - 桌面快捷方式：rune 安装器默认只建开始菜单项（`--desktop-shortcut` 才建桌面 `.lnk`）。
    安装版（`HKCU` 卸载项 `InstallLocation` 指向当前 exe 目录）首次启动时补建桌面快捷方式，
    并在安装根写 `desktop-shortcut` 标记；之后用户删掉快捷方式不再复原，卸载时随安装根一起清。

## 本项目的固定用法

```sh
# UI 回归：先看场景列表，再逐场景出图（不依赖模拟器）
cargo dist headless --list
cargo dist headless --scene home --theme dark
cargo dist headless --scene home --theme dark --baseline target/dev/headless

# Android 冒烟：构建 + 安装 + 启动 + 日志（rune.toml 声明的 dex 自动注入并重签）
cargo dist android --debug --abi arm64-v8a
adb install -r dist/android/pholix-app-arm64-v8a.apk
cargo dist android run --debug --abi x86_64 --logs

# 门禁
cargo dist doctor --strict
cargo dist verify
cargo dist size --out-dir dist
```

`android*` 命令会自动为 `rquickjs-sys` 准备 bindgen 环境：`LIBCLANG_PATH` 缺省取
Xcode 的 libclang，`BINDGEN_EXTRA_CLANG_ARGS` 按 `--abi` 生成
`--target=<clang><minSdk>` 与 `$NDK_HOME/toolchains/llvm/prebuilt/<host>/sysroot`
头文件路径；clang 参数变化时清除 `target/<triple>/<profile>/build/rquickjs-sys`
的过期绑定；已显式设置的值不覆盖。

`rune.toml` 中与这些命令相关的键：`[rune-dist] all`（`all` 的平台与顺序）、
`[rune-dist.verify] scenes/size/golden`、`[rune-dist.dev] avd/inspect_port`、
`[rune-dist.android] sources/strip/compress_native_libs`、`[rune-dist.icons] source`。
`[bundle]`/`[android]` 仍归官方 Rune CLI（`[bundle] min_macos` 由工具导出为
`MACOSX_DEPLOYMENT_TARGET`；`[android] minify`/`proguard_rules` 由官方 CLI 的 R8 收缩读取）。

## Android 构建：工具链自动发现与 Kotlin 胶水

`android [--debug] [--abi ABI]` 与 `android run` 不需要手动 export Android 相关环境变量：
rune-dist 自己按「已导出的变量 → 标准安装位置」发现并导出：

| 工具 | 发现顺序 |
| --- | --- |
| SDK | `ANDROID_HOME` / `ANDROID_SDK_ROOT` → `~/Library/Android/sdk`、`~/Android/Sdk`、`~/Android/sdk` |
| NDK | `ANDROID_NDK_LATEST_HOME` / `ANDROID_NDK_HOME` / `NDK_HOME` / `ANDROID_NDK_ROOT` → `<sdk>/ndk` 下最新版本 |
| JDK | `JAVA_HOME` → Android Studio 自带 JBR → macOS `/usr/libexec/java_home`（并把 JBR/bin 前置到 PATH） |
| kotlinc | `KOTLIN_HOME` → Android Studio 自带 kotlinc（rune-dist 自动建 shim） |
| C/C++ | 上游设置 `CC_<target>`/`AR_<target>`；rune-dist 补 `CXX_<target>`（NDK `<clang><api>-clang++`），`RUSTC_WRAPPER=sccache` 时对子进程移除该变量 |
| libclang / bindgen | rune-dist 的 `bindgen.rs` 推导（`LIBCLANG_PATH`、`BINDGEN_EXTRA_CLANG_ARGS`），并在参数变化时清理 `rquickjs-sys` 过期绑定 |

- 多 ABI：未显式 `--abi`/`--split-per-abi` 时，`android build` 按 `rune.toml` 的 `[android] abis` 逐个 ABI 各调一次 `rune android build --abi=…`（每个 ABI 的 bindgen 目标不同）；`all` 里的 Android 步骤同样生效。
- `android run` 未显式 `--abi` 时，rune-dist 按在线设备的 `ro.product.cpu.abi` 推导并追加 `--abi`；没有设备时由 rune-dist 启动模拟器后自行探测（此时建议显式传 `--abi`，C/bindgen 环境才会按该 ABI 注入）。
- `[rune-dist.android] sources = ["packaging/android/kotlin"]` 会把 wry 的最小 Kotlin 胶水与 Rune 宿主一起编译（`rune android build --source`）。
- `[rune-dist.android] strip = "symbols"` 与 `compress_native_libs = true` 只对 release 打包加 `--strip=symbols --compress-native-libs`；`--debug` 不剥离，命令行显式 `--strip`/`--compact`/`--keep-debug-symbols` 优先。
- `[android] minify = true` 与 `proguard_rules = ["packaging/android/proguard-rules.pro"]` 由官方 Rune CLI 在 release 打包时启用 R8 收缩 DEX；规则 keep 住自有 Kotlin 宿主类（Rust 侧 JNI 按名字访问）。
- **不提交 Kotlin 编译产物**：`rune android build` 的 `--source` 只收 `.kt`/`.java` 源码，kotlinc 类路径只有 `android.jar`，没有预编译 jar/classes 入口；Rune 宿主本身也是 Kotlin，每次构建都必须调用 kotlinc，因此用自动发现工具链替代提交产物复用。
- 缺失目录保护：清理 `rquickjs-sys` 缓存前先判断目录存在，避免首次构建失败。

## 已核对的本地结果

- `headless --list`：`home`、`live`、`media`、`player`、`settings`、`cast`、`web`。
- `headless --scene home`：产出 `target/dev/headless/home-dark.png`（2.3MB）与
  `home-dark.json`（47 个实例、首帧 26.76ms）。
- `verify`：`cargo test --workspace` + `home` 场景 `960x600` 截图，与
  `packaging/golden/home.png` 逐字节比较；重跑通过（12s，测试已缓存）。golden
  受字体与 UI 文案影响，改界面后用 `verify --bless` 刷新并随改动提交。
- Android 无环境变量构建：`env -u ANDROID_HOME -u ANDROID_SDK_ROOT -u ANDROID_NDK_HOME -u NDK_HOME -u ANDROID_NDK_ROOT -u JAVA_HOME -u KOTLIN_HOME cargo dist android --debug --abi x86_64` 成功产出 `dist/android/pholix-app-x86_64.apk`（自动发现 SDK/NDK/JDK/kotlinc，25 个 `.kt` 与 1 个 `.java` 一起编译）。
- Android release 多 ABI：`cargo dist android` 产出 `dist/android/pholix-app-arm64-v8a.apk`（35M）与 `pholix-app-armeabi-v7a.apk`（33M），strip+compress 由 `[rune-dist.android]` 配置提供，manifest 为 `profile: release / version: 0.1.0`。
- `app::tests::home_renders_sites_and_opens_browse` 用 `Runtime::click("site-0")`
  驱动真实的 `on_press` 处理器，`poll` 消费点击后 `screen == Browse`；这是点击
  链路在无模拟器环境下的固定回归。

## 发现工具缺口时

先读本仓 pin 的 Rune rev 与 `../rune-dist/src`，确认是工具问题而不是项目
配置问题；修工具时保持零第三方依赖，并补 `src/tests.rs`。改完在同一次提交里记录
到本节（命令、预期、实际）。
