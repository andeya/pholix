//! 系统屏幕亮度与媒体音量：直接读写系统当前值。
//!
//! - Android：屏幕亮度走本应用窗口覆盖（`WindowManager.LayoutParams.screenBrightness`，
//!   不改系统设置、无需特殊权限），媒体音量走 `AudioManager` 的 `STREAM_MUSIC`。
//! - iOS：屏幕亮度读写 `UIScreen.mainScreen.brightness`，离开播放页时还原原值；系统媒体
//!   音量没有公开 setter，[`volume_supported`] 为 `false`。
//! - 桌面 / Web：没有公开系统接口，[`brightness_supported`] / [`volume_supported`] 为
//!   `false`，由应用回落为舞台遮罩与播放器增益。

use crate::PlatformError;

/// 当前平台能否读写系统/窗口亮度。
#[must_use]
pub const fn brightness_supported() -> bool {
    cfg!(any(target_os = "android", target_os = "ios"))
}

/// 当前平台能否读写系统媒体音量。
#[must_use]
pub const fn volume_supported() -> bool {
    cfg!(target_os = "android")
}

/// 系统当前屏幕亮度（0..1）；平台不支持或读取失败时为 `None`。
#[must_use]
pub fn screen_brightness() -> Option<f32> {
    #[cfg(target_os = "android")]
    {
        android::screen_brightness()
    }
    #[cfg(target_os = "ios")]
    {
        ios::screen_brightness()
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        None
    }
}

/// 把播放窗口/屏幕亮度设为 `level`（0..1）。
///
/// Android 只覆盖本应用窗口（退出播放页用 [`clear_screen_brightness`] 清掉覆盖），
/// iOS 直接写全局 `UIScreen.mainScreen.brightness`（退出时还原进入前的亮度）。
///
/// # Errors
/// 非移动平台，或宿主 Activity / UIKit 不可用。
pub fn set_screen_brightness(level: f32) -> Result<(), PlatformError> {
    let level = level.clamp(0.0, 1.0);
    #[cfg(target_os = "android")]
    {
        android::set_screen_brightness(level)
    }
    #[cfg(target_os = "ios")]
    {
        ios::set_screen_brightness(level)
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let _ = level;
        Err(PlatformError::new("当前平台不支持系统亮度"))
    }
}

/// 撤销 [`set_screen_brightness`]：Android 清掉窗口覆盖回到系统亮度；iOS 还原进入前的亮度。
///
/// # Errors
/// 非移动平台，或宿主不可用。
pub fn clear_screen_brightness() -> Result<(), PlatformError> {
    #[cfg(target_os = "android")]
    {
        android::clear_screen_brightness()
    }
    #[cfg(target_os = "ios")]
    {
        ios::clear_screen_brightness()
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        Err(PlatformError::new("当前平台不支持系统亮度"))
    }
}

/// 系统当前媒体音量（0..1）；平台不支持或读取失败时为 `None`。
#[must_use]
pub fn media_volume() -> Option<f32> {
    #[cfg(target_os = "android")]
    {
        android::media_volume()
    }
    #[cfg(not(target_os = "android"))]
    {
        None
    }
}

/// 把系统媒体音量设为 `level`（0..1），不弹系统音量条。
///
/// # Errors
/// 非 Android 平台，或宿主 Activity 不可用。
pub fn set_media_volume(level: f32) -> Result<(), PlatformError> {
    let level = level.clamp(0.0, 1.0);
    #[cfg(target_os = "android")]
    {
        android::set_media_volume(level)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = level;
        Err(PlatformError::new("当前平台不支持系统音量"))
    }
}

#[cfg(target_os = "android")]
mod android {
    use crate::PlatformError;
    use crate::android::imp::{BridgeError, activity, clear_java_exception, vm};
    use jni::JNIEnv;
    use jni::objects::{JObject, JValue};

    /// 在 `PholixActivity.current` 上调一个返回基本类型的 Kotlin 方法。
    fn with_activity<T>(
        f: impl for<'local> FnOnce(&mut JNIEnv<'local>, &JObject<'local>) -> Result<T, BridgeError>,
    ) -> Result<T, PlatformError> {
        let vm = vm().map_err(|error| PlatformError::new(error.to_string()))?;
        let mut env = vm
            .attach_current_thread()
            .map_err(|error| PlatformError::new(format!("JNI 附加失败：{error}")))?;
        let result = (|| {
            let activity = activity(&mut env)?;
            f(&mut env, &activity)
        })();
        if result.is_err() {
            clear_java_exception(&mut env);
        }
        result.map_err(|error| PlatformError::new(error.to_string()))
    }

    pub(super) fn screen_brightness() -> Option<f32> {
        with_activity(|env, activity| {
            Ok(env
                .call_method(activity, "systemBrightness", "()F", &[])?
                .f()?)
        })
        .ok()
        .filter(|value| value.is_finite())
        .map(|value| value.clamp(0.0, 1.0))
    }

    pub(super) fn set_screen_brightness(level: f32) -> Result<(), PlatformError> {
        with_activity(|env, activity| {
            env.call_method(
                activity,
                "applyWindowBrightness",
                "(F)V",
                &[JValue::Float(level)],
            )?;
            Ok(())
        })
    }

    pub(super) fn clear_screen_brightness() -> Result<(), PlatformError> {
        // `WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE`（-1）清除窗口覆盖。
        with_activity(|env, activity| {
            env.call_method(
                activity,
                "applyWindowBrightness",
                "(F)V",
                &[JValue::Float(-1.0)],
            )?;
            Ok(())
        })
    }

    pub(super) fn media_volume() -> Option<f32> {
        with_activity(|env, activity| {
            Ok(env.call_method(activity, "systemVolume", "()F", &[])?.f()?)
        })
        .ok()
        .filter(|value| value.is_finite())
        .map(|value| value.clamp(0.0, 1.0))
    }

    pub(super) fn set_media_volume(level: f32) -> Result<(), PlatformError> {
        with_activity(|env, activity| {
            env.call_method(
                activity,
                "applySystemVolume",
                "(F)V",
                &[JValue::Float(level)],
            )?;
            Ok(())
        })
    }
}

#[cfg(target_os = "ios")]
mod ios {
    #![allow(unsafe_code, reason = "UIScreen 亮度只有 Objective-C 运行时接口")]

    use std::ffi::c_void;
    use std::sync::{Mutex, PoisonError};

    use rune_objc::{AnyObject, lookup_class, msg_send};

    use crate::PlatformError;

    /// 进入播放页前的系统屏幕亮度：第一次写入时记下，退出播放页时还原。
    static ORIGINAL: Mutex<Option<f32>> = Mutex::new(None);

    // libdispatch 主队列：UIScreen 是 UIKit 对象，只能在主线程读写；调用方可能来自轮询线程。
    #[link(name = "System", kind = "dylib")]
    unsafe extern "C" {
        static _dispatch_main_q: u8;
        fn dispatch_async_f(
            queue: *const u8,
            context: *mut c_void,
            work: extern "C" fn(*mut c_void),
        );
    }

    pub(super) fn screen_brightness() -> Option<f32> {
        let class = lookup_class(c"UIScreen")?;
        // SAFETY: `UIScreen` 是 UIKit 公开类；`mainScreen` 在主线程的输入回调里读取。
        let screen: *mut AnyObject = unsafe { msg_send![class, mainScreen] };
        if screen.is_null() {
            return None;
        }
        // SAFETY: `screen` 非空，`brightness` 是 UIScreen 的 CGFloat 只读属性（64 位下为 f64）。
        let value: f64 = unsafe { msg_send![screen, brightness] };
        value.is_finite().then(|| (value as f32).clamp(0.0, 1.0))
    }

    pub(super) fn set_screen_brightness(level: f32) -> Result<(), PlatformError> {
        if lookup_class(c"UIScreen").is_none() {
            return Err(PlatformError::new("UIKit 尚未就绪"));
        }
        {
            let mut original = ORIGINAL.lock().unwrap_or_else(PoisonError::into_inner);
            if original.is_none() {
                *original = screen_brightness();
            }
        }
        apply_on_main(level);
        Ok(())
    }

    pub(super) fn clear_screen_brightness() -> Result<(), PlatformError> {
        let original = ORIGINAL
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(level) = original {
            apply_on_main(level);
        }
        Ok(())
    }

    fn apply_on_main(level: f32) {
        let payload = Box::into_raw(Box::new(level));
        // SAFETY: `_dispatch_main_q` 是 libdispatch 的全局主队列；`payload` 由回调取回并释放。
        unsafe {
            dispatch_async_f(
                std::ptr::addr_of!(_dispatch_main_q),
                payload.cast::<c_void>(),
                apply_on_main_work,
            );
        }
    }

    extern "C" fn apply_on_main_work(context: *mut c_void) {
        // SAFETY: `context` 是 `apply_on_main` 里 `Box::into_raw` 的 `f32` 指针，只在此取回一次。
        let level = unsafe { *Box::from_raw(context.cast::<f32>()) };
        let Some(class) = lookup_class(c"UIScreen") else {
            return;
        };
        // SAFETY: 主线程上取 `UIScreen.mainScreen`，对象非空时写 `brightness`（CGFloat = f64）。
        unsafe {
            let screen: *mut AnyObject = msg_send![class, mainScreen];
            if !screen.is_null() {
                let () = msg_send![screen, setBrightness: f64::from(level)];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn desktop_reports_unsupported_and_declines_native_calls() {
        if cfg!(any(target_os = "android", target_os = "ios")) {
            return;
        }
        assert!(!brightness_supported());
        assert!(!volume_supported());
        assert!(screen_brightness().is_none());
        assert!(media_volume().is_none());
        assert_eq!(
            set_screen_brightness(0.5).unwrap_err().message(),
            "当前平台不支持系统亮度"
        );
        assert_eq!(
            clear_screen_brightness().unwrap_err().message(),
            "当前平台不支持系统亮度"
        );
        assert_eq!(
            set_media_volume(0.5).unwrap_err().message(),
            "当前平台不支持系统音量"
        );
    }
}
