//! 桌面开发工具特性的挂载点。
//!
//! 本 crate 不承载功能代码：它的唯一作用是通过依赖 `rune` 打开
//! `headless`/`devtools`/`cpu-boot`。根包把它挂在桌面目标的可选依赖上，
//! 由默认特性 `dev-tools` 打开；发布打包用 `--no-default-features` 关掉，
//! 移动端与 Web 目标不解析这条依赖，默认构建就不带开发工具。

// 只为通过 feature 统一打开 rune 的 headless/devtools/cpu-boot 特性，代码不直接调用 rune。
use rune as _;

/// 桌面开发工具已编进本构建；根包据此判断 `PHOLIX_SCENE` 等取证入口是否可用。
pub const ENABLED: bool = true;
