//! 平台宿主适配：Android/iOS/desktop/Web 的播放、通知、文件与深链。

pub mod android;
#[cfg(not(target_arch = "wasm32"))]
pub mod audio;
pub mod notify;

pub mod update;
pub mod webview;

pub use android::install_package;

/// 用系统外部能力打开 `url`：Android 走 `ACTION_VIEW`，其它平台返回不支持
/// （调用方回退到 Rune 的 `Tx::open_url`）。
///
/// # Errors
/// 非 Android 目标、JNI 不可用或系统拒绝该 Intent。
pub fn open_external(url: &str) -> Result<(), String> {
    android::start_intent(url, None)
}
