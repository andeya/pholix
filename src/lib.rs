//! Pholix — 跨平台影视聚合播放器。
//!
//! 分层：根包只做装配（[`app`]），领域能力在 `crates/pholix-*`，页面在 `features/*`。
//! 三个入口共用同一份 [`app::app`]：桌面 `run`、wasm `try_run`、iOS `view_app`；
//! Android 由 [`rune::android_main`] 生成。

pub mod app;
mod catalog;

/// 桌面开发工具（headless 取证、devtools/inspect、cpu-boot）是否编进本构建。
///
/// 由 `dev-tools` 特性经桌面目标下的 `pholix-dev-tools` 挂载 crate 打开。
#[cfg(all(
    feature = "dev-tools",
    any(target_os = "macos", target_os = "linux", target_os = "windows")
))]
pub const DEV_TOOLS: bool = pholix_dev_tools::ENABLED;
/// 桌面开发工具（headless 取证、devtools/inspect、cpu-boot）是否编进本构建。
#[cfg(not(all(
    feature = "dev-tools",
    any(target_os = "macos", target_os = "linux", target_os = "windows")
)))]
pub const DEV_TOOLS: bool = false;
#[cfg(not(target_arch = "wasm32"))]
mod pcm;
mod report;
#[cfg(not(target_arch = "wasm32"))]
pub mod speech;
mod webparse;

/// 桌面、Android、iOS 共用的启动函数。
pub fn start() {
    // Windows 安装器入口：双击 setup.exe（RNWINSETUP_V1 overlay）或带
    // `--install-windows`/`--uninstall` 参数时在此接管并退出；普通启动立即返回。
    // 调用也保证 `RNWININSTALL_V1` marker 存活在最终 PE 里（rune bundle 校验）。
    #[cfg(windows)]
    rune_update::win_install::run_if_asked_with_product(|| None, || None);
    // Windows：接管 exe 内嵌图标，并给安装版补齐桌面快捷方式。
    #[cfg(windows)]
    app::windows::startup();
    app::run();
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn wasm_start() {
    // 浏览器里 panic 只会变成 `unreachable`；先把原因打到 console。
    console_error_panic_hook::set_once();
    if let Err(err) = app::app().try_run() {
        wasm_bindgen::throw_str(&err);
    }
}

#[cfg(target_os = "android")]
rune::android_main!(start);

/// iOS 宿主调用的 C 入口：返回 +1 retain 的 `UIView *`。
#[cfg(target_os = "ios")]
#[expect(unsafe_code, reason = "iOS 宿主通过 C ABI 调用")]
#[unsafe(no_mangle)]
pub extern "C" fn pholix_create_view() -> *mut std::ffi::c_void {
    rune::ios::view_app(app::app())
}
