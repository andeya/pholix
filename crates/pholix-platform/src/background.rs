//! Android 后台播放：前台 `mediaPlayback` 服务 + `MediaStyle` 通知。
//!
//! Android 8+ 应用退到后台后，只有前台服务能保住进程与音频；Rune 宿主在 `Activity.onStop`
//! 默认会暂停播放器，[`keep_playing_in_background`] 让宿主跳过这次暂停（配合前台服务）。
//! 通知上的播放/暂停与锁屏媒体键都经 `RuneMediaSession` 回传播放器。
//!
//! 其它平台没有前台服务限制，这些调用是空操作（iOS 由 `UIBackgroundModes: audio` 与
//! AVAudioSession 承载后台音频）。

use crate::PlatformError;

/// 当前平台是否需要显式的前台播放服务（Android）。
#[must_use]
pub const fn supported() -> bool {
    cfg!(target_os = "android")
}

/// 让宿主在 Activity `onStop`（锁屏、回到桌面）时保留播放器继续出声。
///
/// # Errors
/// Android 宿主 Activity 未就绪。其它平台恒为 `Ok(())`。
pub fn keep_playing_in_background(enabled: bool) -> Result<(), PlatformError> {
    #[cfg(target_os = "android")]
    {
        android::keep_playing_in_background(enabled)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = enabled;
        Ok(())
    }
}

/// 显示或更新后台播放通知；首次调用拉起前台服务。
///
/// 需在应用仍处于前台时调用（Android 12+ 限制后台启动前台服务）。
///
/// # Errors
/// Android 宿主 Activity 未就绪或系统拒绝启动服务。其它平台恒为 `Ok(())`。
pub fn show_playback_notification(
    title: &str,
    text: &str,
    playing: bool,
) -> Result<(), PlatformError> {
    #[cfg(target_os = "android")]
    {
        android::show_playback_notification(title, text, playing)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (title, text, playing);
        Ok(())
    }
}

/// 停止前台服务并移除后台播放通知。
///
/// # Errors
/// Android 宿主 Activity 未就绪。其它平台恒为 `Ok(())`。
pub fn hide_playback_notification() -> Result<(), PlatformError> {
    #[cfg(target_os = "android")]
    {
        android::hide_playback_notification()
    }
    #[cfg(not(target_os = "android"))]
    {
        Ok(())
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

    pub(super) fn keep_playing_in_background(enabled: bool) -> Result<(), PlatformError> {
        with_activity(|env, activity| {
            env.call_method(
                activity,
                "setKeepPlayingInBackground",
                "(Z)V",
                &[JValue::Bool(u8::from(enabled))],
            )?;
            Ok(())
        })
    }

    pub(super) fn show_playback_notification(
        title: &str,
        text: &str,
        playing: bool,
    ) -> Result<(), PlatformError> {
        with_activity(|env, activity| {
            let title = env.new_string(title)?;
            let text = env.new_string(text)?;
            env.call_method(
                activity,
                "showPlaybackNotification",
                "(Ljava/lang/String;Ljava/lang/String;Z)V",
                &[
                    JValue::Object(&title),
                    JValue::Object(&text),
                    JValue::Bool(u8::from(playing)),
                ],
            )?;
            Ok(())
        })
    }

    pub(super) fn hide_playback_notification() -> Result<(), PlatformError> {
        with_activity(|env, activity| {
            env.call_method(activity, "hidePlaybackNotification", "()V", &[])?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn desktop_notification_calls_are_noops() {
        if cfg!(target_os = "android") {
            return;
        }
        assert!(!supported());
        assert!(keep_playing_in_background(true).is_ok());
        assert!(show_playback_notification("片名", "第 1 集", true).is_ok());
        assert!(hide_playback_notification().is_ok());
    }
}
