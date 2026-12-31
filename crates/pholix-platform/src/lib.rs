//! 平台宿主适配：Android/iOS/desktop/Web 的播放、通知、文件与深链。

pub mod android;
#[cfg(not(target_arch = "wasm32"))]
pub mod audio;
pub mod background;
pub mod notify;
pub mod orientation;
pub mod pip;
pub mod system;

pub mod update;
pub mod webview;

pub use android::install_package;

/// 平台能力调用失败；消息保留底层原因，可直接写进界面提示。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformError(String);

impl PlatformError {
    /// 用一条面向用户的说明构造错误。
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }

    /// 底层消息。
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for PlatformError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PlatformError {}

impl From<String> for PlatformError {
    fn from(message: String) -> Self {
        Self(message)
    }
}

/// 用系统外部能力打开 `url`：Android 走 `ACTION_VIEW`，其它平台返回不支持
/// （调用方回退到 Rune 的 `Tx::open_url`）。
///
/// # Errors
/// 非 Android 目标、JNI 不可用或系统拒绝该 Intent。
pub fn open_external(url: &str) -> Result<(), PlatformError> {
    android::start_intent(url, None)
}
