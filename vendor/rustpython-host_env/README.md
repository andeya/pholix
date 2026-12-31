# rustpython-host_env（vendored 补丁）

上游 `rustpython-host_env 0.6.0`（crates.io，MIT）在 iOS 上编译失败：

1. `src/socket.rs` 用 `#[cfg(target_vendor = "apple")]` 导出 `SYSPROTO_CONTROL`、`AF_SYSTEM`、
   `PF_SYSTEM` 等 macOS 专有常量，iOS 的 `libc` 里没有 → 收窄为 `target_os = "macos"`。
2. `src/os.rs` 的 `system()` 在 `#[cfg(any(unix, windows))]` 下调用 `libc::system`，iOS 不导出
   → iOS/tvOS/watchOS 返回 `-1`（Python 侧表现为命令失败，不会 fork/exec）。

除这两处 `cfg` 与回退实现外与 0.6.0 完全一致，不引入行为差异。升级 RustPython 时先确认上游是否
已修复，修复后删除本目录与根 `Cargo.toml` 的 `[patch.crates-io]`。

3. 32 位 Android（`armeabi-v7a`：bionic 的 32 位 `passwd` 没有 `pw_gecos`，64 位有）
   `src/pwd.rs` 的 `gecos` 回空串，`pwd.getpwnam` 的其余字段不变。

4. Windows 且 `rustpython-vm` 关闭默认 features（pholix 只开 `compiler`+`freeze-stdlib`，
   不含 `host_env`）时，host_env 的 `ctypes` feature 未启用，但 `src/wmi.rs`（Windows 下
   无条件编译）引用了 `crate::ctypes`：把用到的三个包装（`wcslen`/`sys_alloc_string_len`/
   `sys_free_string`）内联为等价的 windows-sys 直接调用，行为不变。
5. `src/cert_store.rs`（Windows 下无条件编译）需要 `Win32_Security_Cryptography`，上游
   Cargo.toml 的 windows-sys features 没列 → 补进 `Cargo.toml`（本仓依赖图里没有其他
   crate 会通过 feature 统一打开它）。
