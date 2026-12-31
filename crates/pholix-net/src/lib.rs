//! 网络层：`catvod/net` 的纯函数与原生 HTTP 客户端。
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
mod pattern;
#[cfg(not(target_arch = "wasm32"))]
pub mod socket;
#[cfg(not(target_arch = "wasm32"))]
pub mod ws;

/// 默认移动端 UA；封面请求、插件 `getUserAgent` 共用同一串。
pub const DEFAULT_USER_AGENT: &str =
    "Mozilla/5.0 (Linux; Android 13) AppleWebKit/537.36 Chrome/120 Safari/537.36";

/// 用户覆盖的 UA；空串表示使用 [`DEFAULT_USER_AGENT`]。
static USER_AGENT: std::sync::RwLock<Option<String>> = std::sync::RwLock::new(None);

/// 设置全局 UA；空白值恢复默认。原生 HTTP 客户端、封面与插件 `getUserAgent` 共用。
pub fn set_user_agent(value: &str) {
    let value = value.trim();
    let mut slot = USER_AGENT
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *slot = (!value.is_empty()).then(|| value.to_owned());
}

/// 当前生效的 UA：用户覆盖优先，否则默认移动端 UA。
#[must_use]
pub fn user_agent() -> String {
    USER_AGENT
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
        .unwrap_or_else(|| DEFAULT_USER_AGENT.to_owned())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    #[test]
    fn user_agent_override_round_trips_and_resets() {
        super::set_user_agent("  Custom/1.0  ");
        assert_eq!(super::user_agent(), "Custom/1.0");
        super::set_user_agent("   ");
        assert_eq!(super::user_agent(), super::DEFAULT_USER_AGENT);
    }
}
