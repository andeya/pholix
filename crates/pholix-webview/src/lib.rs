//! 跨平台 WebView 抽象：接口、错误、「网页解析」协议与登录 Cookie 回传。
//!
//! 两个需要内嵌网页的场景：
//! 1. **网页解析**（`Parse` type 0/2/3/4、`JX`）：把 jxs 解析站拼成
//!    `<base>/parse?jxs=..&url=..` 的页面塞进 WebView，等页面里某个 iframe 跳到
//!    播放地址（导航拦截），再把这个地址交给播放器。
//! 2. **网页登录**（插件 `openWeb`）：打开登录页，用户登录后从 WebView 的 Cookie 罐里
//!    读回 Cookie，写进应用的共享 Cookie 罐，插件后续请求就能带上登录态。
//!
//! 这里只定义与平台无关的部分，不依赖 Rune；平台后端在 `pholix-platform::webview`
//! （macOS/Windows/Linux/iOS/Android 都用 Tauri 的 `wry`：桌面与 iOS 是 `NativeView`
//! 子视图，Android 是覆盖在 Rune 视图上的 `WebView`，最小 Kotlin 胶水在
//! `packaging/android/kotlin/`）。本 crate 提供：
//! - [`WebViewHost`]：各平台实现的事情（加载、执行脚本、取回消息、读 Cookie、关闭）；
//! - [`parse_page_url`]：解析页地址（与 `pholix-server` 的 `/parse` 同一约定）；
//! - [`sniff_play_url`]：判断一条被拦截的导航/消息是不是播放地址；
//! - [`cookie_header`]：把 WebView Cookie 拼成请求头值。
//!
//! 平台能力差异（真机矩阵见 `docs/architecture.md` §6.7）：
//! 桌面三平台、iOS 与 Android 都用系统 WebView（WKWebView / WebView2 / WebKitGTK /
//! Android WebView），能拿到 iframe 的导航回调与 Cookie；浏览器里的跨域 iframe 读不到
//! 地址，因此 Web 端返回 [`WebViewError::Unsupported`]，由调用方降级为「外部浏览器打开
//! + 手动粘贴 Cookie」。

use std::fmt;

/// WebView 的失败原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebViewError {
    /// 当前平台没有可用的 WebView 后端，附一句给用户看的说明。
    Unsupported(&'static str),
    /// 后端可用但这次操作失败（创建视图、脚本报错、页面加载失败）。
    Failed(String),
}

impl fmt::Display for WebViewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported(reason) => f.write_str(reason),
            Self::Failed(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for WebViewError {}

/// View 的定位与尺寸（逻辑像素，原点在宿主窗口左上角）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// 一条 WebView 里读到的 Cookie（只保留回填请求头需要的字段）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebViewCookie {
    pub name: String,
    pub value: String,
}

/// 把 Cookie 列表拼成 `Cookie` 请求头值：`a=1; b=2`。
#[must_use]
pub fn cookie_header(cookies: &[WebViewCookie]) -> String {
    cookies
        .iter()
        .filter(|cookie| !cookie.name.is_empty())
        .map(|cookie| format!("{}={}", cookie.name, cookie.value))
        .collect::<Vec<_>>()
        .join("; ")
}

/// 各平台 WebView 需要实现的事情。
pub trait WebViewHost {
    /// 加载页面（`parse_page_url` 的结果）。
    ///
    /// # Errors
    /// 后端不可用或页面加载被拒绝。
    fn load(&mut self, url: &str) -> Result<(), WebViewError>;

    /// 在页面里执行一段脚本。
    ///
    /// # Errors
    /// 后端不可用或脚本执行失败。
    fn eval(&mut self, js: &str) -> Result<(), WebViewError>;

    /// 取回一条待处理消息（被拦截的导航或页面脚本回传），没有则 `None`。
    fn poll(&mut self) -> Option<String>;

    /// 读取该 URL 会带上的 Cookie（登录页回填用）。
    ///
    /// # Errors
    /// 后端不可用或 Cookie 存储读取失败。
    fn cookies_for_url(&self, url: &str) -> Result<Vec<WebViewCookie>, WebViewError>;

    /// 关闭视图并释放后端。
    fn close(&mut self);
}

/// 解析页地址：`<base>/parse?jxs=<jxs>&url=<url>`。
///
/// `proxy_base` 是本地代理服务的根（`http://127.0.0.1:<port>`）；两个参数都按
/// RFC 3986 的 query 分量转义，jxs 本身含 `;` 分隔符，不能提前拆开。
#[must_use]
pub fn parse_page_url(proxy_base: &str, jxs: &str, url: &str) -> String {
    let base = proxy_base.trim_end_matches('/');
    format!(
        "{base}/parse?jxs={}&url={}",
        percent_encoding::utf8_percent_encode(jxs, QUERY),
        percent_encoding::utf8_percent_encode(url, QUERY)
    )
}

/// query 分量转义：保留 RFC 3986 的 unreserved 与 URL 里常见的分隔符。
const QUERY: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~')
    .remove(b':')
    .remove(b'/')
    .remove(b'?')
    .remove(b'&')
    .remove(b'=')
    .remove(b';')
    .remove(b',');

/// 媒体扩展名：命中即认为 iframe 已经解析出播放地址。
const MEDIA_EXTENSIONS: [&str; 8] = [
    ".m3u8", ".mp4", ".flv", ".mkv", ".ts", ".mpd", ".m4a", ".mp3",
];

/// 判断 `url` 是否是可直接交给播放器的地址。
///
/// 只看 `http(s)` 与媒体扩展名（忽略 query 与大小写），避免把解析站自己的页面
/// 或 `about:blank` 当成结果。
#[must_use]
pub fn is_media_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return false;
    }
    let (path, query) = lower.split_once('?').unwrap_or((lower.as_str(), ""));
    if has_media_extension(path) {
        return true;
    }
    // 本地代理包裹：`/proxy?url=<原始地址>`，扩展名落在 query 里。
    query.split('&').any(|pair| {
        pair.split_once('=')
            .is_some_and(|(name, value)| name == "url" && has_media_extension(value))
    })
}

/// 路径是否以媒体扩展名结尾。
fn has_media_extension(path: &str) -> bool {
    MEDIA_EXTENSIONS
        .iter()
        .any(|extension| path.ends_with(extension))
}

/// 从一条消息里取出播放地址：消息可以是裸地址，也可以是 `{"url": "..."}`
/// （页面脚本回传的 JSON）。
#[must_use]
pub fn sniff_play_url(message: &str) -> Option<String> {
    let text = message.trim();
    if text.is_empty() {
        return None;
    }
    if is_media_url(text) {
        return Some(text.to_owned());
    }
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let url = value.get("url").and_then(serde_json::Value::as_str)?;
    is_media_url(url).then(|| url.to_owned())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn parse_page_url_escapes_both_parameters() {
        let page = parse_page_url(
            "http://127.0.0.1:9978/",
            "https://a.example/?u=;https://b.example/%20x",
            "https://v.example/p?q=1&r=2",
        );
        assert_eq!(
            page,
            "http://127.0.0.1:9978/parse?jxs=https://a.example/?u=;https://b.example/%2520x&url=https://v.example/p?q=1&r=2"
        );
    }

    #[test]
    fn media_urls_need_scheme_and_extension() {
        assert!(is_media_url("https://cdn.example/a/b.M3U8?token=1"));
        assert!(is_media_url(
            "http://127.0.0.1:9978/proxy?url=https://cdn.example/x.mp4&h=1"
        ));
        assert!(!is_media_url(
            "http://127.0.0.1:9978/proxy?url=https://parse.example/x"
        ));
        assert!(!is_media_url("about:blank"));
        assert!(!is_media_url("https://parse.example/watch?u=x"));
        assert!(!is_media_url("data:video/mp4;base64,AAAA"));
    }

    #[test]
    fn cookie_header_joins_pairs_and_skips_empty_names() {
        let cookies = vec![
            WebViewCookie {
                name: "sid".to_owned(),
                value: "abc".to_owned(),
            },
            WebViewCookie {
                name: String::new(),
                value: "ignored".to_owned(),
            },
            WebViewCookie {
                name: "token".to_owned(),
                value: String::new(),
            },
        ];
        assert_eq!(cookie_header(&cookies), "sid=abc; token=");
        assert_eq!(cookie_header(&[]), "");
    }

    #[test]
    fn sniff_accepts_bare_urls_and_json() {
        assert_eq!(
            sniff_play_url(" https://cdn.example/a.m3u8 ").as_deref(),
            Some("https://cdn.example/a.m3u8")
        );
        assert_eq!(
            sniff_play_url(r#"{"url":"https://cdn.example/a.mp4?x=1"}"#).as_deref(),
            Some("https://cdn.example/a.mp4?x=1")
        );
        assert_eq!(sniff_play_url(r#"{"url":"https://parse.example/x"}"#), None);
        assert_eq!(sniff_play_url(""), None);
        assert_eq!(sniff_play_url("not json"), None);
    }
}
