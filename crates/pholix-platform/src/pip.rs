//! 系统画中画（手机浮窗）。
//!
//! Android 由宿主 Activity 的 `enterPictureInPictureMode` 进入，整个 Activity 窗口缩成系统
//! 浮窗；Rune Android 宿主默认在 `Activity.onPause` 停帧，vendored
//! `RuneActivity.keepRenderingWhilePaused` 钩子让 PiP 期间继续渲染（见 `packaging/android`）。
//! macOS / Web 的 PiP 走 Rune `Player` 自带实现，不经过这里；iOS 的 Rune 播放器用
//! `AVPlayerItemVideoOutput` 出纹理、没有 `AVPlayerLayer`，Rune 侧 PiP 目前是空实现。

use crate::PlatformError;

/// 当前平台是否由应用自己调用系统画中画（Android）。
#[must_use]
pub const fn supported() -> bool {
    cfg!(target_os = "android")
}

/// 当前是否处于系统画中画浮窗中。
#[must_use]
pub fn is_active() -> bool {
    #[cfg(target_os = "android")]
    {
        android::is_active()
    }
    #[cfg(not(target_os = "android"))]
    {
        false
    }
}

/// 进入系统画中画；`width` / `height` 为视频原始尺寸，用来定浮窗宽高比（未知传 0）。
///
/// # Errors
/// 非 Android 平台、宿主 Activity 未就绪或系统拒绝进入。
pub fn enter(width: u32, height: u32) -> Result<(), PlatformError> {
    #[cfg(target_os = "android")]
    {
        android::enter(width, height)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (width, height);
        Err(PlatformError::new("当前平台不支持系统画中画"))
    }
}

/// 退出系统画中画，把播放页带回前台。
///
/// # Errors
/// 非 Android 平台或宿主 Activity 未就绪。
pub fn exit() -> Result<(), PlatformError> {
    #[cfg(target_os = "android")]
    {
        android::exit()
    }
    #[cfg(not(target_os = "android"))]
    {
        Err(PlatformError::new("当前平台不支持系统画中画"))
    }
}

#[cfg(target_os = "android")]
mod android {
    use crate::PlatformError;
    use crate::android::imp::{BridgeError, activity, clear_java_exception, vm};
    use jni::JNIEnv;
    use jni::objects::{JObject, JValue};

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

    pub(super) fn is_active() -> bool {
        with_activity(|env, activity| {
            Ok(env
                .call_method(activity, "inPictureInPicture", "()Z", &[])?
                .z()?)
        })
        .unwrap_or(false)
    }

    pub(super) fn enter(width: u32, height: u32) -> Result<(), PlatformError> {
        let width = i32::try_from(width).unwrap_or(0);
        let height = i32::try_from(height).unwrap_or(0);
        let entered = with_activity(|env, activity| {
            Ok(env
                .call_method(
                    activity,
                    "enterPip",
                    "(II)Z",
                    &[JValue::Int(width), JValue::Int(height)],
                )?
                .z()?)
        })?;
        if entered {
            Ok(())
        } else {
            Err(PlatformError::new("系统拒绝进入画中画"))
        }
    }

    pub(super) fn exit() -> Result<(), PlatformError> {
        with_activity(|env, activity| {
            env.call_method(activity, "exitPip", "()V", &[])?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn desktop_reports_unsupported_pip() {
        if cfg!(target_os = "android") {
            return;
        }
        assert!(!supported());
        assert!(!is_active());
        assert_eq!(
            enter(1920, 1080).unwrap_err().message(),
            "当前平台不支持系统画中画"
        );
        assert_eq!(exit().unwrap_err().message(), "当前平台不支持系统画中画");
    }
}
