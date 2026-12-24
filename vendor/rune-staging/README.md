# rune-staging（vendored 补丁）

上游 `rune-staging`（Rune workspace，pin `12d3a1cf84400808fc11e4a1e84951d82df16f8c`）在
`src/owned.rs` 有一条编译期断言：`Option<rune_gpu::Buffer>` 必须与 `rune_gpu::Buffer` 同宽。

- Metal 后端（macOS/iOS）的 `Buffer` 里有 `Arc` 字段提供 niche，断言成立；
- Vulkan/Noop 后端（Android/Linux/Windows 走 Vulkan 或 noop）的 `Buffer` 是带判别式的 enum，
  `Option<Buffer>` 恒多一个字节 → `aarch64-linux-android` 上 `cargo build` 直接
  `E0080: evaluation panicked`。

包装是 newtype，多一个字节不影响正确性（没有 transmute，也没有按布局做 reinterpret），
所以把断言放宽为 `>=`。升级 Rune 时先确认上游是否已按后端修正，修好后删除本目录与根
`Cargo.toml` 的 `[patch."https://github.com/anomalyco/rune"]`。
