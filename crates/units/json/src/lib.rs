//! `catvod/utils/Json.java` 的 `isObj`/`isArray` 移植。
//!
//! 源文件其余导出依赖 Gson `JsonObject`/`JsonElement` 与 Android `TextUtils`，
//! 由 `pholix-core::config` 直接以 `serde_json::Value` 实现，不再经过 Java 签名。

pub mod port;
