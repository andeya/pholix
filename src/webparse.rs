//! 网页解析（`Parse` type 0/2/3/4 与 JX）的宿主侧状态机。
//!
//! TV 在这些类型上把 jxs 解析站塞进 WebView，等 iframe 跳到播放地址再起播。这里把
//! 「开 WebView → 收播放地址 → 关」封成一个对象，页面只管渲染 [`WebParse::overlay`]
//! 与每帧 [`WebParse::poll`]；平台后端在 `pholix-platform::webview`，不可用时
//! [`WebParse::start`] 直接返回 [`WebViewError::Unsupported`]，调用方降级提示。
//!
//! 超时 20 秒（§6.7）：解析站挂住时不要让用户永远盯着空白页。

use std::time::{Duration, Instant};

use pholix_webview::WebViewError;
#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "ios"
))]
use pholix_webview::WebViewHost;

/// 解析超时。
#[cfg_attr(
    not(any(
        target_os = "macos",
        target_os = "windows",
        target_os = "linux",
        target_os = "ios"
    )),
    allow(dead_code, reason = "只有系统 WebView 后端会读超时；测试也断言它")
)]
pub const TIMEOUT: Duration = Duration::from_secs(20);

impl std::fmt::Debug for WebParse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebParse")
            .field("page", &self.page)
            .finish_non_exhaustive()
    }
}

/// 一次网页解析会话。
pub struct WebParse {
    #[cfg(any(
        target_os = "macos",
        target_os = "windows",
        target_os = "linux",
        target_os = "ios"
    ))]
    inner: Inner,
    deadline: Instant,
    /// 解析站地址，用于提示与降级（外部浏览器打开）。
    pub page: String,
}

#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "ios"
))]
struct Inner {
    host: Box<dyn WebViewHost>,
    /// 宿主通过 `El::native_view` 放置这个容器；WebView 是它的子视图。
    view: rune::NativeView,
}

impl WebParse {
    /// 打开解析页：`<proxy_base>/parse?jxs=<jxs>&url=<url>`。
    ///
    /// # Errors
    /// 平台没有 WebView 后端、本地代理未启动，或创建/加载 WebView 失败。
    pub fn start(jxs: &str, url: &str) -> Result<Self, WebViewError> {
        start(jxs, url)
    }

    /// 取一条解析结果：命中的播放地址。
    pub fn poll(&mut self) -> Option<String> {
        #[cfg(any(
            target_os = "macos",
            target_os = "windows",
            target_os = "linux",
            target_os = "ios"
        ))]
        {
            while let Some(message) = self.inner.host.poll() {
                if let Some(url) = pholix_webview::sniff_play_url(&message) {
                    return Some(url);
                }
            }
        }
        None
    }

    /// 是否已超过解析超时。
    #[must_use]
    pub fn expired(&self) -> bool {
        Instant::now() >= self.deadline
    }

    /// 放置 WebView 的元素；不支持的平台返回 `None`。
    #[must_use]
    pub fn overlay(&self) -> Option<rune::El> {
        #[cfg(any(
            target_os = "macos",
            target_os = "windows",
            target_os = "linux",
            target_os = "ios"
        ))]
        {
            Some(
                rune::el()
                    .key("parse-webview")
                    .w_full()
                    .h_full()
                    .native_view(&self.inner.view),
            )
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "windows",
            target_os = "linux",
            target_os = "ios"
        )))]
        {
            None
        }
    }

    /// 关闭并释放 WebView。
    pub fn close(&mut self) {
        #[cfg(any(
            target_os = "macos",
            target_os = "windows",
            target_os = "linux",
            target_os = "ios"
        ))]
        self.inner.host.close();
    }
}

/// 有系统 WebView 后端：开解析页并返回会话。
#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "ios"
))]
fn start(jxs: &str, url: &str) -> Result<WebParse, WebViewError> {
    let base = pholix_js::proxy_local_base();
    if base.is_empty() {
        return Err(WebViewError::Failed("本地服务未启动".to_owned()));
    }
    let page = pholix_webview::parse_page_url(base, jxs, url);
    let view = rune::NativeView::new();
    let mut host = pholix_platform::webview::mount(&view)?;
    host.load(&page)?;
    Ok(WebParse {
        inner: Inner { host, view },
        deadline: Instant::now() + TIMEOUT,
        page,
    })
}

/// 没有系统 WebView 后端：直接把平台说明回给调用方。
#[cfg(not(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "ios"
)))]
fn start(_: &str, _: &str) -> Result<WebParse, WebViewError> {
    Err(pholix_platform::webview::unsupported())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn timeout_is_twenty_seconds() {
        assert_eq!(TIMEOUT, Duration::from_secs(20));
    }
}
