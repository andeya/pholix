//! 屏幕方向请求：Android 通过 JNI 调宿主 Activity 的 `setRequestedOrientation`，
//! iOS 由应用层经 Rune 的 `Tx::set_system_chrome` 设置支持方向；桌面/Web 不支持。

use crate::PlatformError;

/// 当前平台是否支持请求屏幕方向（Android / iOS）。
#[must_use]
pub const fn supported() -> bool {
    cfg!(any(target_os = "android", target_os = "ios"))
}

/// 请求横屏（`Some(true)`）或竖屏（`Some(false)`），`None` 恢复系统默认。
///
/// Android 走 `PholixActivity.current.setRequestedOrientation`；iOS 的方向由应用层
/// `Tx::set_system_chrome` 设置，这里直接返回成功；其余平台返回不支持。
///
/// # Errors
/// 非移动平台、JNI 不可用或宿主 Activity 尚未就绪。
pub fn set_landscape(landscape: Option<bool>) -> Result<(), PlatformError> {
    #[cfg(target_os = "android")]
    {
        crate::android::set_orientation(landscape)
    }
    #[cfg(target_os = "ios")]
    {
        let _ = landscape;
        Ok(())
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let _ = landscape;
        Err(PlatformError::new("当前平台不支持请求屏幕方向"))
    }
}
