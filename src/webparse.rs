//! 内嵌网页（网页解析与插件登录页）的宿主侧状态机。
//!
//! 在 `Parse` type 0/2/3/4 上把 jxs 解析站塞进 WebView，等 iframe 跳到播放地址再起播；
//! 插件 `openWeb` 则打开登录页，用户登录后读回 WebView 的 Cookie 写进共享 Cookie 罐。
//! 两个场景都由这里封装成「创建槽位 → 进窗口后挂 wry → 轮询/读 Cookie → 关闭」，
//! 页面只负责渲染 [`WebParse::overlay`] / [`WebLogin::overlay`] 与每帧调用 `poll`。
//!
//! 挂载时机：桌面与 iOS 上 `rune::NativeView::new()` 拿到的容器在首帧呈现之前还没有窗口
//! 句柄，wry 在 macOS 上要求容器已经在窗口里（`ns_view.window()` 非空）。所以 `start`
//! 只创建槽位，真正的 `mount` 推迟到 `poll` 里看到 `in_window()` 之后。Android 的
//! `NativeView` 是占位槽位，WebView 由 wry 的 Android 通道覆盖在窗口上，首帧后直接挂载。
//!
//! 超时 20 秒（§6.7）：解析站挂住时不要让用户永远盯着空白页。

use std::time::{Duration, Instant};

#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "ios",
    target_os = "android"
))]
use pholix_webview::WebViewHost;
use pholix_webview::{WebViewCookie, WebViewError};

/// 解析超时。
#[cfg_attr(
    not(any(
        target_os = "macos",
        target_os = "windows",
        target_os = "linux",
        target_os = "ios",
        target_os = "android"
    )),
    allow(dead_code, reason = "只有系统 WebView 后端会读超时；测试也断言它")
)]
pub const TIMEOUT: Duration = Duration::from_secs(20);

/// 网页解析会话。
pub struct WebParse {
    #[cfg(any(
        target_os = "macos",
        target_os = "windows",
        target_os = "linux",
        target_os = "ios",
        target_os = "android"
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
    target_os = "ios",
    target_os = "android"
))]
struct Inner {
    /// 桌面/iOS 由 `El::native_view` 放置的容器，WebView 是它的子视图；Android 上是
    /// 占位槽位，真正的 WebView 由 wry 的 Android 通道覆盖在窗口上。
    view: rune::NativeView,
    host: Option<Box<dyn WebViewHost>>,
    error: Option<String>,
}

#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "ios",
    target_os = "android"
))]
/// 容器是否已经可以挂载 WebView：桌面/iOS 要等 `NativeView` 进入窗口，Android 随时可以。
#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "ios",
    target_os = "android"
))]
fn mount_ready(view: &rune::NativeView) -> bool {
    #[cfg(target_os = "android")]
    {
        let _ = view;
        true
    }
    #[cfg(not(target_os = "android"))]
    {
        view.in_window()
    }
}

#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "ios",
    target_os = "android"
))]
impl Inner {
    /// 容器进入窗口后挂载 wry 并加载页面；只尝试一次，失败原因留给调用方展示。
    fn ensure_mounted(&mut self, page: &str, insets: pholix_platform::webview::OverlayInsets) {
        if self.host.is_some() || self.error.is_some() || !mount_ready(&self.view) {
            return;
        }
        match pholix_platform::webview::mount(&self.view, insets) {
            Ok(mut host) => {
                if let Err(error) = host.load(page) {
                    host.close();
                    self.error = Some(error.to_string());
                } else {
                    self.host = Some(host);
                }
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }
}

impl std::fmt::Debug for WebParse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebParse")
            .field("page", &self.page)
            .finish_non_exhaustive()
    }
}

impl WebParse {
    /// 打开解析页：`<proxy_base>/parse?jxs=<jxs>&url=<url>`。
    ///
    /// 这里只创建原生视图槽位；真正的 WebView 在首帧后由 [`Self::poll`] 挂载。
    ///
    /// # Errors
    /// 平台没有 WebView 后端、本地代理未启动。
    pub fn start(jxs: &str, url: &str) -> Result<Self, WebViewError> {
        start(jxs, url)
    }

    /// 取一条解析结果：命中的播放地址。
    pub fn poll(&mut self) -> Option<String> {
        #[cfg(any(
            target_os = "macos",
            target_os = "windows",
            target_os = "linux",
            target_os = "ios",
            target_os = "android"
        ))]
        {
            self.inner
                .ensure_mounted(&self.page, pholix_platform::webview::OverlayInsets::FULL);
            if let Some(host) = self.inner.host.as_mut() {
                while let Some(message) = host.poll() {
                    if let Some(url) = pholix_webview::sniff_play_url(&message) {
                        return Some(url);
                    }
                }
            }
        }
        None
    }

    /// 取走挂载/加载失败的原因（有则说明本次解析不可用）。
    pub fn take_error(&mut self) -> Option<String> {
        #[cfg(any(
            target_os = "macos",
            target_os = "windows",
            target_os = "linux",
            target_os = "ios",
            target_os = "android"
        ))]
        {
            self.inner.error.take()
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "windows",
            target_os = "linux",
            target_os = "ios",
            target_os = "android"
        )))]
        {
            None
        }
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
            target_os = "ios",
            target_os = "android"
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
            target_os = "ios",
            target_os = "android"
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
            target_os = "ios",
            target_os = "android"
        ))]
        {
            if let Some(mut host) = self.inner.host.take() {
                host.close();
            }
        }
    }
}

/// 插件 `openWeb` 的内嵌登录页：挂系统 WebView，登录后读回该站点的 Cookie。
pub struct WebLogin {
    #[cfg(any(
        target_os = "macos",
        target_os = "windows",
        target_os = "linux",
        target_os = "ios",
        target_os = "android"
    ))]
    inner: Inner,
    /// 登录页地址；也是读回 Cookie 的作用域。
    pub url: String,
}

impl std::fmt::Debug for WebLogin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebLogin")
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

impl WebLogin {
    /// 创建登录页槽位；WebView 在首帧后由 [`Self::poll`] 挂载。
    ///
    /// # Errors
    /// 当前平台没有内嵌 WebView 后端。
    pub fn start(url: &str) -> Result<Self, WebViewError> {
        login_start(url)
    }

    /// 每帧推进：容器进入窗口后挂载并加载登录页。
    pub fn poll(&mut self) {
        #[cfg(any(
            target_os = "macos",
            target_os = "windows",
            target_os = "linux",
            target_os = "ios",
            target_os = "android"
        ))]
        self.inner
            .ensure_mounted(&self.url, pholix_platform::webview::OverlayInsets::LOGIN);
    }

    /// 取走挂载/加载失败的原因。
    pub fn take_error(&mut self) -> Option<String> {
        #[cfg(any(
            target_os = "macos",
            target_os = "windows",
            target_os = "linux",
            target_os = "ios",
            target_os = "android"
        ))]
        {
            self.inner.error.take()
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "windows",
            target_os = "linux",
            target_os = "ios",
            target_os = "android"
        )))]
        {
            None
        }
    }

    /// 读取登录页当前带上的 Cookie。
    ///
    /// # Errors
    /// WebView 还没挂载完成，或后端读取失败。
    pub fn cookies(&self) -> Result<Vec<WebViewCookie>, WebViewError> {
        #[cfg(any(
            target_os = "macos",
            target_os = "windows",
            target_os = "linux",
            target_os = "ios",
            target_os = "android"
        ))]
        {
            if let Some(error) = self.inner.error.as_deref() {
                return Err(WebViewError::Failed(error.to_owned()));
            }
            let Some(host) = self.inner.host.as_ref() else {
                return Err(WebViewError::Failed("登录页还没有准备好".to_owned()));
            };
            host.cookies_for_url(&self.url)
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "windows",
            target_os = "linux",
            target_os = "ios",
            target_os = "android"
        )))]
        {
            Err(pholix_platform::webview::unsupported())
        }
    }

    /// 放置 WebView 的元素；不支持的平台返回 `None`。
    #[must_use]
    pub fn overlay(&self) -> Option<rune::El> {
        #[cfg(any(
            target_os = "macos",
            target_os = "windows",
            target_os = "linux",
            target_os = "ios",
            target_os = "android"
        ))]
        {
            Some(
                rune::el()
                    .key("web-login-view")
                    .w_full()
                    .h_full()
                    .native_view(&self.inner.view),
            )
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "windows",
            target_os = "linux",
            target_os = "ios",
            target_os = "android"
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
            target_os = "ios",
            target_os = "android"
        ))]
        {
            if let Some(mut host) = self.inner.host.take() {
                host.close();
            }
        }
    }
}

/// 有系统 WebView 后端：开解析页并返回会话。
#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "ios",
    target_os = "android"
))]
fn start(jxs: &str, url: &str) -> Result<WebParse, WebViewError> {
    let base = pholix_js::proxy_local_base();
    if base.is_empty() {
        return Err(WebViewError::Failed("本地服务未启动".to_owned()));
    }
    let page = pholix_webview::parse_page_url(base, jxs, url);
    Ok(WebParse {
        inner: Inner {
            view: rune::NativeView::new(),
            host: None,
            error: None,
        },
        deadline: Instant::now() + TIMEOUT,
        page,
    })
}

/// 没有系统 WebView 后端：直接把平台说明回给调用方。
#[cfg(not(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "ios",
    target_os = "android"
)))]
fn start(_: &str, _: &str) -> Result<WebParse, WebViewError> {
    Err(pholix_platform::webview::unsupported())
}

#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "ios",
    target_os = "android"
))]
fn login_start(url: &str) -> Result<WebLogin, WebViewError> {
    Ok(WebLogin {
        inner: Inner {
            view: rune::NativeView::new(),
            host: None,
            error: None,
        },
        url: url.to_owned(),
    })
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "ios",
    target_os = "android"
)))]
fn login_start(_: &str) -> Result<WebLogin, WebViewError> {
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

    #[test]
    fn login_webview_reports_cookies_unavailable_before_mount() {
        let Ok(mut login) = WebLogin::start("https://example.com/login") else {
            return; // 无系统 WebView 的平台只验证降级分支
        };
        login.poll();
        assert!(
            login.cookies().is_err(),
            "首帧前还没有挂载 WebView，读 Cookie 应返回可展示的错误"
        );
    }
}
