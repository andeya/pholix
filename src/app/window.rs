//! 桌面主窗口的运行时属性：保存窗口句柄并应用「窗口始终置顶」偏好。

// `load_settings` 等只在桌面平台用得上，移动端整段被 cfg 掉，导入跟着一起收窄。
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
use super::*;

/// 当前主窗口句柄：由 `App::on_window` 在原生窗口创建/重建时刷新。
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
static WINDOW: std::sync::Mutex<Option<rune::WindowHandle>> = std::sync::Mutex::new(None);

/// 启动窗口选项：首次映射前就带上已保存的置顶偏好，避免窗口先显示再跳到顶层。
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub(crate) fn window_options() -> rune::WindowOptions {
    rune::WindowOptions::default().always_on_top(load_settings().always_on_top)
}

/// 原生窗口（重新）创建时记下句柄，并把已保存的置顶偏好应用上去。
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub(crate) fn remember_window(window: &rune::WindowHandle) {
    {
        let mut slot = match WINDOW.lock() {
            Ok(slot) => slot,
            Err(poisoned) => poisoned.into_inner(),
        };
        *slot = Some(window.clone());
    }
    window.set_always_on_top(load_settings().always_on_top);
}

/// 把「窗口始终置顶」偏好应用到当前主窗口；窗口尚未创建或非桌面平台时仅保留偏好。
pub(crate) fn apply_always_on_top(on: bool) {
    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
    {
        let handle = match WINDOW.lock() {
            Ok(slot) => (*slot).clone(),
            Err(poisoned) => (*poisoned.into_inner()).clone(),
        };
        if let Some(window) = handle {
            window.set_always_on_top(on);
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    let _ = on;
}
