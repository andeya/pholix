//! 网络层：TV `catvod/net` 的纯函数与原生 HTTP 客户端。
//!
//! 当前里程碑只覆盖原生（桌面/移动）宿主；`wasm32` 使用浏览器 `fetch` 的适配在 Web 里程碑接入。

pub mod cache;
#[cfg(not(target_arch = "wasm32"))]
pub mod doh;
pub mod doh_config;
#[cfg(not(target_arch = "wasm32"))]
pub mod download;
#[cfg(not(target_arch = "wasm32"))]
pub mod http;
#[cfg(target_arch = "wasm32")]
#[path = "http_wasm.rs"]
pub mod http;
pub mod options;
#[cfg(not(target_arch = "wasm32"))]
pub mod socket;
#[cfg(not(target_arch = "wasm32"))]
pub mod ws;
