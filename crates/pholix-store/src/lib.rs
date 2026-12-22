//! 跨平台存储：原生用 SQLite（schema 对齐 TV Room v36），Web 用 IndexedDB（后续里程碑）。
//!
//! 表结构与 `TV/app/schemas/com.fongmi.android.tv.db.AppDatabase/36.json` 一致，
//! `PRAGMA user_version` 直接使用 36，便于读取 TV 导出的数据库。

#[cfg(not(target_arch = "wasm32"))]
pub mod backup;
#[cfg(not(target_arch = "wasm32"))]
pub mod backup_file;
pub mod model;
#[cfg(not(target_arch = "wasm32"))]
mod sqlite;

#[cfg(not(target_arch = "wasm32"))]
pub use sqlite::{Database, SCHEMA_VERSION, StoreError};
