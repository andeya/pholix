//! 内嵌网页用的系统 WebView：把系统的 WebView 挂到 Rune 的 `NativeView` 上。
//!
//! 后端直接用 Tauri 的 WebView 库 `wry`（与 Tauri 自身同一实现，`build_as_child` 子视图模式）：
//! - **macOS / Windows / Linux**：`NSView` / `HWND` / WebKitGTK 原生子视图。
//! - **iOS**：`rune::NativeView` 通过 `HasWindowHandle`（`UiKitWindowHandle`）暴露容器
//!   `UIView`，wry 走 `wkwebview::new_as_child` 的 UiKit 分支，导航拦截由
//!   `WKNavigationDelegate` 提供。
//!
//! 调用方必须先确认 `NativeView::in_window()` 为真再调用 [`mount`]：wry 在 macOS 上要求
//! 容器已经挂进窗口（`ns_view.window()` 非空），首帧之前挂载会 panic；Rune 文档也把
//! `in_window()` 标为构造 WKWebView / wry 子视图的前置条件。
//!
//! 不支持的两条路径返回 [`WebViewError::Unsupported`]，由调用方降级为「外部浏览器打开
//! 页面 + 手动回填 Cookie」，差异记在 `docs/architecture.md` §6.9 与平台矩阵：
//! - **Android**：wry 的 Android 后端需要 Kotlin 胶水与 `WebViewClient` 子类（违反 §1），
//!   轮询 `getUrl()` 也读不到跨域 iframe 的最终地址；
//! - **Web**：浏览器里跨域 iframe 的地址不可读（同源策略）。

use pholix_webview::WebViewError;
#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "ios"
))]
use pholix_webview::WebViewHost;

/// 创建挂到 `view` 上的系统 WebView。
///
/// # Errors
/// 平台不支持，或系统 WebView 创建失败（wry 的 `build_as_child` 返回 `Err`）。
#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "ios"
))]
pub fn mount(view: &rune::NativeView) -> Result<Box<dyn WebViewHost>, WebViewError> {
    system::SystemWebView::mount(view).map(|webview| Box::new(webview) as Box<dyn WebViewHost>)
}

/// 当前平台不支持网页解析；`reason` 是给用户看的说明。
#[must_use]
#[cfg(not(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "ios"
)))]
pub fn unsupported() -> WebViewError {
    #[cfg(target_os = "android")]
    {
        WebViewError::Unsupported("Android 暂不支持网页解析，请用外部浏览器")
    }
    #[cfg(target_arch = "wasm32")]
    {
        WebViewError::Unsupported("浏览器里无法读取跨域解析页，请用新标签打开")
    }
    #[cfg(not(any(target_os = "ios", target_os = "android", target_arch = "wasm32")))]
    {
        WebViewError::Unsupported("当前平台暂不支持网页解析")
    }
}

#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "ios"
))]
mod system {
    use std::sync::mpsc::{Receiver, channel};

    use pholix_webview::{WebViewCookie, WebViewError, WebViewHost};

    /// `wry` 的 WebView 挂在 Rune 的 `NativeView` 容器里：容器的尺寸由 Rune 布局决定，
    /// 子视图自动铺满，所以这里不需要自己算矩形。
    pub(super) struct SystemWebView {
        webview: wry::WebView,
        inbox: Receiver<String>,
    }

    impl SystemWebView {
        pub(super) fn mount(view: &rune::NativeView) -> Result<Self, WebViewError> {
            let (sender, inbox) = channel();
            let navigation = sender.clone();
            let webview = wry::WebViewBuilder::new()
                // 解析页的 iframe 跳到播放地址时拦下，不真的导航。
                .with_navigation_handler(move |url| {
                    if pholix_webview::is_media_url(&url) {
                        let _ = navigation.send(url);
                        return false;
                    }
                    true
                })
                // 页面脚本 `window.ipc.postMessage(...)` 回传（登录 Cookie 等）。
                .with_ipc_handler(move |request| {
                    let _ = sender.send(request.body().clone());
                })
                .build_as_child(view)
                .map_err(|error| WebViewError::Failed(format!("创建系统 WebView 失败：{error}")))?;
            Ok(Self { webview, inbox })
        }
    }

    impl WebViewHost for SystemWebView {
        fn load(&mut self, url: &str) -> Result<(), WebViewError> {
            self.webview
                .load_url(url)
                .map_err(|error| WebViewError::Failed(format!("加载解析页失败：{error}")))
        }

        fn eval(&mut self, js: &str) -> Result<(), WebViewError> {
            self.webview
                .evaluate_script(js)
                .map_err(|error| WebViewError::Failed(format!("执行页面脚本失败：{error}")))
        }

        fn poll(&mut self) -> Option<String> {
            self.inbox.try_recv().ok()
        }

        fn cookies_for_url(&self, url: &str) -> Result<Vec<WebViewCookie>, WebViewError> {
            let cookies = self
                .webview
                .cookies_for_url(url)
                .map_err(|error| WebViewError::Failed(format!("读取网页登录信息失败：{error}")))?;
            Ok(cookies
                .into_iter()
                .map(|cookie| WebViewCookie {
                    name: cookie.name().to_owned(),
                    value: cookie.value().to_owned(),
                })
                .collect())
        }

        fn close(&mut self) {
            // 容器由 Rune 持有；先隐藏，随后宿主丢弃 `SystemWebView` 时 wry 释放 WebView。
            let _ = self.webview.set_visible(false);
        }
    }
}
