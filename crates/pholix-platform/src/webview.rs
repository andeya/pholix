//! 内嵌网页用的系统 WebView。
//!
//! 后端直接用 Tauri 的 WebView 库 `wry`（与 Tauri 自身同一实现）：
//! - **macOS / Windows / Linux**：`NSView` / `HWND` / WebKitGTK 原生子视图，挂到 Rune 的
//!   `NativeView` 容器里（`build_as_child`）。
//! - **iOS**：`rune::NativeView` 通过 `HasWindowHandle`（`UiKitWindowHandle`）暴露容器
//!   `UIView`，wry 走 `wkwebview::new_as_child` 的 UiKit 分支，导航拦截由
//!   `WKNavigationDelegate` 提供。
//! - **Android**：Rune 的 `NativeView` 在 Android 上是占位槽位，wry 走自己的 Android
//!   通道（`WryActivity` / `RustWebView` / `Ipc` 等 Kotlin 胶水放在
//!   `packaging/android/kotlin/`，由 `rune-pkg android` 的 `sources` 编译进 APK）。
//!   WebView 覆盖在 Rune 视图之上，用 [`OverlayInsets`] 给应用内的工具栏让位；
//!   生命周期与导航拦截仍由 Rust 侧持有。
//!
//! 桌面与 iOS 的调用方必须先确认 `NativeView::in_window()` 为真再调用 [`mount`]：wry 在
//! macOS 上要求容器已经挂进窗口（`ns_view.window()` 非空），首帧之前挂载会 panic；Rune
//! 文档也把 `in_window()` 标为构造 WKWebView / wry 子视图的前置条件。Android 没有容器，
//! 由 [`mount`] 自己取当前 Activity 并初始化 wry 的 Android 通道。
//!
//! Web 端（浏览器里跨域 iframe 的地址不可读，同源策略）返回 [`WebViewError::Unsupported`]，
//! 由调用方降级为「外部浏览器打开页面 + 手动回填 Cookie」，差异记在
//! `docs/architecture.md` §6.7 与平台矩阵。

use pholix_webview::WebViewError;
#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "ios",
    target_os = "android"
))]
use pholix_webview::WebViewHost;

/// Android 覆盖层相对 Rune 窗口的留白（dp）；其它平台忽略，由 Rune 布局决定尺寸。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverlayInsets {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl OverlayInsets {
    /// 铺满整个窗口（网页解析页）。
    pub const FULL: Self = Self {
        left: 0.0,
        top: 0.0,
        right: 0.0,
        bottom: 0.0,
    };
    /// 内嵌登录页：给顶部工具栏、地址和提示让位，与 `web-login-host` 占位框对齐。
    pub const LOGIN: Self = Self {
        left: 16.0,
        top: 120.0,
        right: 16.0,
        bottom: 30.0,
    };
}

/// 创建挂到 `view` 上的系统 WebView。
///
/// # Errors
/// 平台不支持，或系统 WebView 创建失败（wry 的 `build_as_child` 返回 `Err`）。
#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "ios",
    target_os = "android"
))]
pub fn mount(
    view: &rune::NativeView,
    insets: OverlayInsets,
) -> Result<Box<dyn WebViewHost>, WebViewError> {
    system::SystemWebView::mount(view, insets)
        .map(|webview| Box::new(webview) as Box<dyn WebViewHost>)
}

/// 当前平台不支持网页解析；`reason` 是给用户看的说明。
#[must_use]
#[cfg(not(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "ios",
    target_os = "android"
)))]
pub fn unsupported() -> WebViewError {
    #[cfg(target_arch = "wasm32")]
    {
        WebViewError::Unsupported("浏览器里无法读取跨域解析页，请用新标签打开")
    }
    #[cfg(not(any(target_arch = "wasm32")))]
    {
        WebViewError::Unsupported("当前平台暂不支持网页解析")
    }
}

#[cfg(target_os = "android")]
mod android {
    //! wry 的 Android 通道初始化：取当前 `PholixActivity` 与主线程 Looper，交给
    //! `wry::android_setup`。必须在 UI 线程（有 Looper 且当前已附加 JNIEnv）上调用一次。

    #![allow(
        unsafe_code,
        reason = "Android 宿主能力与 wry 初始化只能经 JNI 与 unsafe API 取得"
    )]

    use std::sync::OnceLock;

    use pholix_webview::WebViewError;
    use wry::prelude::jni::JavaVM;
    use wry::prelude::jni::objects::JValue;
    use wry::prelude::ndk::looper::ThreadLooper;

    /// APK 包名，与 `packaging/android/AndroidManifest.xml` 的 `package` 一致。
    const PACKAGE: &str = "dev.pholix.app";
    /// Kotlin 宿主 Activity，见 `packaging/android/kotlin/dev/pholix/app/PholixActivity.kt`。
    const ACTIVITY_CLASS: &str = "dev/pholix/app/PholixActivity";
    const ACTIVITY_SIG: &str = "Ldev/pholix/app/PholixActivity;";

    /// 只记录成功：失败时下次挂载会重试（例如 Activity 还没就绪）。
    static SETUP: OnceLock<()> = OnceLock::new();

    /// 初始化 wry 的 Android 通道（进程内只成功一次）。
    pub(super) fn ensure_setup() -> Result<(), WebViewError> {
        if SETUP.get().is_some() {
            return Ok(());
        }
        setup().map_err(WebViewError::Failed)?;
        let _ = SETUP.set(());
        Ok(())
    }

    fn setup() -> Result<(), String> {
        let pointer = rune_core::android_jni::notify_vm();
        if pointer.is_null() {
            return Err("JNI_OnLoad 尚未运行，取不到 JavaVM".to_owned());
        }
        // SAFETY: `pointer` 是 ART 在 `JNI_OnLoad` 交给 `rune::android_main!` 的进程级
        // `JavaVM*`，进程存活期间有效；`JavaVM` 没有 Drop，不会销毁它。
        let vm = unsafe { JavaVM::from_raw(pointer.cast()) }
            .map_err(|error| format!("取 JavaVM 失败：{error}"))?;
        // UI 线程本来就已附加 JNIEnv；用永久附加拿到可交给 wry 长期持有的 `JNIEnv`。
        let mut env = vm
            .attach_current_thread_permanently()
            .map_err(|error| format!("JNI 附加失败：{error}"))?;
        let class = match env.find_class(ACTIVITY_CLASS) {
            Ok(class) => class,
            Err(error) => {
                let _ = env.exception_clear();
                return Err(format!("找不到 Android 宿主 Activity：{error}"));
            }
        };
        let activity = match env
            .get_static_field(&class, "current", ACTIVITY_SIG)
            .and_then(|value| value.l())
        {
            Ok(activity) => activity,
            Err(error) => {
                let _ = env.exception_clear();
                return Err(format!("读取当前 Activity 失败：{error}"));
            }
        };
        if activity.is_null() {
            return Err("Android 宿主 Activity 尚未就绪".to_owned());
        }
        let activity = match env.new_global_ref(&activity) {
            Ok(activity) => activity,
            Err(error) => {
                let _ = env.exception_clear();
                return Err(format!("保存 Activity 引用失败：{error}"));
            }
        };
        let looper = ThreadLooper::for_thread()
            .ok_or_else(|| "当前线程没有 Android Looper，无法初始化内嵌网页".to_owned())?;
        // SAFETY: 在 UI 线程（主 Looper）上调用，`env` 是该线程的 JNIEnv，`activity` 是当前
        // Activity 的全局引用；wry 把管道 fd 注册到这个 Looper 上，后续回调仍在同一线程。
        unsafe { wry::android_setup(PACKAGE, env, &looper, activity) };
        Ok(())
    }

    /// 设置覆盖层相对窗口的留白（dp）。
    pub(super) fn set_insets(webview: &wry::WebView, insets: super::OverlayInsets) {
        use wry::WebViewExtAndroid as _;
        webview.handle().exec(move |env, _activity, webview| {
            if webview.is_null() {
                return;
            }
            let args = [
                JValue::Float(insets.left),
                JValue::Float(insets.top),
                JValue::Float(insets.right),
                JValue::Float(insets.bottom),
            ];
            if env
                .call_method(webview, "setOverlayInsetsDp", "(FFFF)V", &args)
                .is_err()
            {
                // 失败会在 UI 线程留下待处理异常，必须清掉，避免影响后续 JNI 调用。
                let _ = env.exception_clear();
            }
        });
    }

    /// 显示或隐藏覆盖层。
    pub(super) fn set_visible(webview: &wry::WebView, visible: bool) {
        use wry::WebViewExtAndroid as _;
        webview.handle().exec(move |env, _activity, webview| {
            if webview.is_null() {
                return;
            }
            if env
                .call_method(
                    webview,
                    "setOverlayVisible",
                    "(Z)V",
                    &[JValue::Bool(u8::from(visible))],
                )
                .is_err()
            {
                let _ = env.exception_clear();
            }
        });
    }

    /// 停止加载、隐藏并从覆盖层移除 WebView。
    pub(super) fn destroy(webview: &wry::WebView) {
        use wry::WebViewExtAndroid as _;
        webview.handle().exec(|env, _activity, webview| {
            if webview.is_null() {
                return;
            }
            if env
                .call_method(webview, "destroyOverlay", "()V", &[])
                .is_err()
            {
                let _ = env.exception_clear();
            }
        });
    }
}

#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "ios",
    target_os = "android"
))]
mod system {
    use std::sync::mpsc::{Receiver, channel};

    use pholix_webview::{WebViewCookie, WebViewError, WebViewHost};

    use super::OverlayInsets;

    /// `wry` 的 WebView：桌面与 iOS 挂在 Rune 的 `NativeView` 容器里（尺寸由 Rune 布局
    /// 决定，子视图自动铺满）；Android 覆盖在 Rune 视图之上，由 [`OverlayInsets`] 定位。
    pub(super) struct SystemWebView {
        webview: wry::WebView,
        inbox: Receiver<String>,
    }

    impl SystemWebView {
        pub(super) fn mount(
            view: &rune::NativeView,
            insets: OverlayInsets,
        ) -> Result<Self, WebViewError> {
            #[cfg(target_os = "android")]
            super::android::ensure_setup()?;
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
            #[cfg(target_os = "android")]
            {
                // 覆盖层位置：登录页让开顶部工具栏，解析页铺满。
                super::android::set_insets(&webview, insets);
            }
            #[cfg(not(target_os = "android"))]
            let _ = insets;
            Ok(Self { webview, inbox })
        }

        #[cfg(target_os = "android")]
        fn show_overlay(&self, visible: bool) {
            super::android::set_visible(&self.webview, visible);
        }
    }

    impl WebViewHost for SystemWebView {
        fn load(&mut self, url: &str) -> Result<(), WebViewError> {
            self.webview
                .load_url(url)
                .map_err(|error| WebViewError::Failed(format!("加载解析页失败：{error}")))?;
            #[cfg(target_os = "android")]
            self.show_overlay(true);
            Ok(())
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
            #[cfg(target_os = "android")]
            super::android::destroy(&self.webview);
            // 容器由 Rune 持有；先隐藏，随后宿主丢弃 `SystemWebView` 时 wry 释放 WebView。
            let _ = self.webview.set_visible(false);
        }
    }
}
