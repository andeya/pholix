//! Android Jar 爬虫宿主抽象（DexClassLoader 经 JNI 注入）。
//!
//! 运行 JAR 插件需要 JVM/Dalvik，纯 Rust 没有 dex 运行时，因此只提供类名枚举：
//! `classes::spider_classes` 读 JAR 里的 `.class` 常量池，列出实现 CatVod `Spider`
//! 的类，等价于 TV `JarLoader` 的类扫描结果。

pub mod classes;

pub use classes::{ClassInfo, JarError, spider_classes};

/// `/load` 收到 `csp_` 前缀时的固定原因（TV 用 `DexClassLoader`，本项目无 dex 运行时）。
pub const UNSUPPORTED_REASON: &str = "DexClassLoader 需要 JVM/Dalvik，纯 Rust 无 dex 运行时";
