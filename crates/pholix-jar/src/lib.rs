//! Jar 爬虫宿主：按平台选择运行 CatVod `Spider` 插件的 Java 运行时。
//!
//! - [`classes`] 只读 JAR 常量池枚举实现 CatVod `Spider` 的类名（类扫描）；
//! - 非 Android 原生端：[`dex`] 用纯 Rust 的 `dexvm` 在进程内解释 DEX，并注册 CatVod 宿主原生表（[`host`]）；
//! - Android：[`art`] 通过 JNI 交给系统运行时，加固 JAR 的 `.so` 由系统加载；
//! - wasm32 没有 Java 运行时，Web 端 Jar 站点保持「当前平台不支持」。

pub mod classes;

pub use classes::{ClassInfo, JarError, spider_classes};

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
mod annotations;
#[cfg(target_os = "android")]
pub mod art;
#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
mod auto_stubs;
#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
pub mod dex;
#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
pub mod host;
#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
mod host_android;
#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
mod host_java;
#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
mod regex_cache;
#[cfg(not(target_arch = "wasm32"))]
mod spider;

#[cfg(not(target_arch = "wasm32"))]
pub use spider::{JarSpider, JarSpiderOptions};
#[cfg(target_os = "android")]
pub use spider::ProxyHandle;
#[cfg(target_os = "android")]
pub use art::ProxyStream;

/// 远程调试服务（pholix-server）的 `/load` 收到 `csp_` 前缀时的固定原因：
/// 该服务只跑 JS/Python 调试会话，不加载 JAR 插件。
pub const UNSUPPORTED_REASON: &str = "调试服务暂不加载 JAR 插件，请在应用内直接使用该点播源";
