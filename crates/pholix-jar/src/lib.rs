//! Android Jar 爬虫宿主：原生端用纯 Rust DEX 运行时（`dexvm`）在进程内执行 CatVod `Spider`。
//!
//! - [`classes`] 只读 JAR 常量池枚举实现 CatVod `Spider` 的类名（类扫描）；
//! - [`dex`] 在原生端加载 DEX、注册 CatVod 宿主原生表（[`host`]）并按 `Spider` trait 调用插件；
//! - wasm32 没有 DEX 运行时，Web 端 Jar 站点保持「当前平台不支持」。

pub mod classes;

pub use classes::{ClassInfo, JarError, spider_classes};

#[cfg(not(target_arch = "wasm32"))]
mod annotations;
#[cfg(not(target_arch = "wasm32"))]
mod auto_stubs;
#[cfg(not(target_arch = "wasm32"))]
pub mod dex;
#[cfg(not(target_arch = "wasm32"))]
pub mod host;
#[cfg(not(target_arch = "wasm32"))]
mod host_android;
#[cfg(not(target_arch = "wasm32"))]
mod host_java;
#[cfg(not(target_arch = "wasm32"))]
mod regex_cache;

#[cfg(not(target_arch = "wasm32"))]
pub use dex::{JarSpider, JarSpiderOptions};

/// 远程调试服务（pholix-server）的 `/load` 收到 `csp_` 前缀时的固定原因：
/// 该服务只跑 JS/Python 调试会话，不加载 JAR 插件。
pub const UNSUPPORTED_REASON: &str = "调试服务暂不加载 JAR 插件，请在应用内直接使用该点播源";
