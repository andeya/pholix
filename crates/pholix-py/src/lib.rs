//! Python 爬虫运行时：内嵌 `rustpython-vm`，按的 `Spider` 方法名调用模块级函数。
//!
//! 约定（与 [`pholix_js`] 的 JS 插件一致）：参数是一个 JSON 数组，解释器把数组展开成位置参数；
//! 返回值被 `json.dumps` 成字符串回传。模块可以 `import json/base64/re/...`（rustpython 标准库），
//! 网络走 `pholix_host` 原生模块而不是 `requests`。

#[cfg(not(target_arch = "wasm32"))]
mod compat;
#[cfg(not(target_arch = "wasm32"))]
mod host;
#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
mod shims;
#[cfg(not(target_arch = "wasm32"))]
mod spider;

#[cfg(not(target_arch = "wasm32"))]
pub use crate::spider::{PySpider, PySpiderOptions};
