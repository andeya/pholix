//! Android JNI 宿主桥：任意 scheme 的外部拉起与 APK 安装。
//!
//! 这两件事都在 Java 侧（`Intent`、`PackageInstaller`）；这里用 `jni` crate 直接调
//! 同名 Android API，不写 Java/Kotlin 胶水。上下文与 `JavaVM` 取自 Rune 的 Android 宿主
//! （`rune::android::application_context` / `java_vm`），因此所有 Intent 都带
//! `FLAG_ACTIVITY_NEW_TASK`。其它平台返回「不支持」，由上层回退。

use crate::PlatformError;

use std::path::Path;

/// 用系统默认应用打开 `uri`（`ACTION_VIEW`），`mime` 非空时一并设置类型。
///
/// # Errors
/// 非 Android 目标、JNI 不可用或 Activity 拒绝该 Intent。
pub fn start_intent(uri: &str, mime: Option<&str>) -> Result<(), PlatformError> {
    if uri.trim().is_empty() {
        return Err(PlatformError::new("外部地址为空"));
    }
    #[cfg(target_os = "android")]
    {
        imp::start_intent(uri, mime)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = mime;
        Err(PlatformError::new("当前平台不支持外部拉起"))
    }
}

/// 请求横屏（`Some(true)`）/ 竖屏（`Some(false)`）/ 系统默认（`None`）。
///
/// 调 `PholixActivity.current.setRequestedOrientation(...)`（Kotlin 宿主只在 `onCreate`
/// 记下 `current`，方向请求本身是 Android 标准 API）。
///
/// # Errors
/// 非 Android 目标、JNI 不可用或宿主 Activity 尚未就绪。
pub fn set_orientation(landscape: Option<bool>) -> Result<(), PlatformError> {
    #[cfg(target_os = "android")]
    {
        imp::set_orientation(landscape)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = landscape;
        Err(PlatformError::new("当前平台不支持请求屏幕方向"))
    }
}

/// 旧版（API < 30）沉浸式全屏的系统栏可见性标志。
///
/// 隐藏时用 `IMMERSIVE_STICKY | FULLSCREEN | HIDE_NAVIGATION`，并从屏幕边缘滑出；
/// 恢复时只保留边到边布局标志，与 Rune 的 `configureEdgeToEdge` 保持一致。
#[must_use]
pub fn legacy_system_bar_flags(hidden: bool) -> i32 {
    // android.view.View 的 SYSTEM_UI_FLAG_*：LAYOUT_STABLE=1、HIDE_NAVIGATION=2、
    // FULLSCREEN=4、LAYOUT_HIDE_NAVIGATION=0x200、LAYOUT_FULLSCREEN=0x400、IMMERSIVE_STICKY=0x1000。
    const LAYOUT_STABLE: i32 = 0x1;
    const HIDE_NAVIGATION: i32 = 0x2;
    const FULLSCREEN: i32 = 0x4;
    const LAYOUT_HIDE_NAVIGATION: i32 = 0x200;
    const LAYOUT_FULLSCREEN: i32 = 0x400;
    const IMMERSIVE_STICKY: i32 = 0x1000;
    let layout = LAYOUT_STABLE | LAYOUT_HIDE_NAVIGATION | LAYOUT_FULLSCREEN;
    if hidden {
        layout | HIDE_NAVIGATION | FULLSCREEN | IMMERSIVE_STICKY
    } else {
        layout
    }
}

/// 进入/退出沉浸式全屏：隐藏或恢复状态栏与导航栏。
///
/// Rune 的 Android 宿主只做边到边布局与系统栏图标配色，不隐藏系统栏；播放器全屏必须自己调
/// `WindowInsetsController`（API 30+）或 `View.setSystemUiVisibility`（API 26–29）。
///
/// # Errors
/// 非 Android 目标、JNI 不可用或宿主 Activity 尚未就绪。
pub fn set_system_bars_hidden(hidden: bool) -> Result<(), PlatformError> {
    #[cfg(target_os = "android")]
    {
        imp::set_system_bars_hidden(hidden)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = hidden;
        Err(PlatformError::new("当前平台不支持隐藏系统栏"))
    }
}

/// 走 `PackageInstaller` 安装 `path` 指向的 APK（系统弹安装确认框）。
///
/// # Errors
/// 非 Android 目标、读包失败、缺 `REQUEST_INSTALL_PACKAGES` 或系统拒绝会话。
pub fn install_package(path: &Path) -> Result<(), PlatformError> {
    #[cfg(target_os = "android")]
    {
        imp::install_package(path)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = path;
        Err(PlatformError::new("当前平台不支持安装 APK"))
    }
}

#[cfg(target_os = "android")]
pub(crate) mod imp {
    #![allow(unsafe_code, reason = "Android 宿主能力只能经 JNI 取得")]

    use std::fmt;
    use std::io::Read as _;
    use std::path::Path;
    use std::sync::LazyLock;

    use crate::PlatformError;
    use jni::objects::{GlobalRef, JClass, JObject, JValue};
    use jni::sys::{JavaVM as RawJavaVM, jint};
    use jni::{JNIEnv, JavaVM};

    const FLAG_ACTIVITY_NEW_TASK: jint = 0x1000_0000;
    const MODE_FULL_INSTALL: jint = 1;
    const FLAG_IMMUTABLE: jint = 0x0400_0000;
    const FLAG_UPDATE_CURRENT: jint = 0x0800_0000;
    const CHUNK: usize = 64 * 1024;

    /// 进程内已创建的 JVM；首次使用时向 JNI 查询。
    static VM: LazyLock<Result<JavaVM, PlatformError>> = LazyLock::new(create_vm);

    /// JNI 调用与本地 IO 的统一错误。
    pub(crate) enum BridgeError {
        Jni(jni::errors::Error),
        Io(std::io::Error),
        Message(String),
    }

    impl fmt::Display for BridgeError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            match self {
                Self::Jni(error) => write!(f, "JNI 调用失败：{error}"),
                Self::Io(error) => write!(f, "读写失败：{error}"),
                Self::Message(message) => f.write_str(message),
            }
        }
    }

    impl From<jni::errors::Error> for BridgeError {
        fn from(error: jni::errors::Error) -> Self {
            Self::Jni(error)
        }
    }

    impl From<std::io::Error> for BridgeError {
        fn from(error: std::io::Error) -> Self {
            Self::Io(error)
        }
    }

    pub(crate) fn vm() -> Result<&'static JavaVM, BridgeError> {
        match &*VM {
            Ok(vm) => Ok(vm),
            Err(message) => Err(BridgeError::Message(message.message().to_owned())),
        }
    }

    /// 取 `rune::android_main!` 在 `JNI_OnLoad` 记下的进程 `JavaVM*`。
    ///
    /// Android 应用进程不能调用 `JNI_GetCreatedJavaVMs`（NDK 不导出该符号，链接期即失败），
    /// 唯一可靠的来源是 ART 在加载 `cdylib` 时传给 `JNI_OnLoad` 的 `JavaVM*`，由 Rune 统一持有。
    fn create_vm() -> Result<JavaVM, PlatformError> {
        let Some(pointer) = rune::android::java_vm() else {
            return Err(PlatformError::new("JNI_OnLoad 尚未运行，取不到 JavaVM"));
        };
        // SAFETY: 指针是 ART 传给 JNI_OnLoad 的进程级 JavaVM，进程存活期间不会失效；
        // jni::JavaVM 没有 Drop，进程内只存一份静态引用，不会去销毁它。
        unsafe { JavaVM::from_raw(pointer.as_ptr().cast::<RawJavaVM>()) }
            .map_err(|error| PlatformError::new(error.to_string()))
    }

    /// 取 Rune 在首个视图绑定时记下的 Android `Application` 上下文（进程级全局引用）。
    /// Jar 爬虫宿主（`pholix-jar`）需要的 ART 入口：进程 `JavaVM` 与 `Application` 上下文的全局引用。
    ///
    /// # Errors
    /// `JNI_OnLoad` 尚未运行、上下文不可用或 JNI 调用失败。
    pub(crate) fn art_runtime() -> Result<(JavaVM, GlobalRef), String> {
        let vm = vm().map_err(|error| error.to_string())?;
        let mut env = vm
            .attach_current_thread()
            .map_err(|error| format!("JNI 附加失败：{error}"))?;
        let context = application(&mut env).map_err(|error| error.to_string())?;
        let context = env
            .new_global_ref(&context)
            .map_err(|error| format!("Android 上下文引用创建失败：{error}"))?;
        // SAFETY: 与 `create_vm` 同一来源——Rune 在 `JNI_OnLoad` 记下的进程级 `JavaVM*`，进程存活期间有效；
        // `JavaVM` 没有 `Drop`，这里再包一层句柄交给调用方，不会重复销毁。
        let vm = unsafe { JavaVM::from_raw(vm.get_java_vm_pointer()) }
            .map_err(|error| error.to_string())?;
        Ok((vm, context))
    }

    pub(crate) fn application<'local>(
        env: &mut JNIEnv<'local>,
    ) -> Result<JObject<'local>, BridgeError> {
        let Some(context) = rune::android::application_context() else {
            return Err(BridgeError::Message("Android 上下文不可用".to_owned()));
        };
        // SAFETY: `application_context()` 返回 Rune 持有的进程级 JNI 全局引用，进程存活期间有效；
        // `JObject` 只是借用句柄，不会在 Drop 时删除该全局引用，这里复制成本地引用供本次调用使用。
        let global = unsafe { JObject::from_raw(context.as_ptr().cast()) };
        Ok(env.new_local_ref(&global)?)
    }

    /// 清掉当前线程上挂起的 Java 异常并把栈打到日志。
    ///
    /// `jni` crate 的调用在 Java 抛异常时只返回 `Err(JavaException)`，异常仍挂在
    /// `JNIEnv` 上；不清掉的话，原生回调返回 Java 时 ART 会把异常从回调点重新抛出，
    /// 无人捕获就直接杀掉进程。这里同时 `ExceptionDescribe` 把 Java 栈写进 logcat
    /// （Rune 把 stderr 转发到 logcat 的 `Rune` 标签），便于真机定位。
    pub(crate) fn clear_java_exception(env: &mut JNIEnv<'_>) {
        if !env.exception_check().unwrap_or(false) {
            return;
        }
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }

    pub(super) fn start_intent(uri: &str, mime: Option<&str>) -> Result<(), PlatformError> {
        let vm = vm().map_err(|error| error.to_string())?;
        let mut env = vm
            .attach_current_thread()
            .map_err(|error| format!("JNI 附加失败：{error}"))?;
        let result = view_intent(&mut env, uri, mime);
        if result.is_err() {
            clear_java_exception(&mut env);
        }
        result.map_err(|error| PlatformError::new(format!("无法打开 {uri}：{error}")))
    }

    fn view_intent(env: &mut JNIEnv<'_>, uri: &str, mime: Option<&str>) -> Result<(), BridgeError> {
        let context = application(env)?;
        let action = env.new_string("android.intent.action.VIEW")?;
        let intent = env.new_object(
            "android/content/Intent",
            "(Ljava/lang/String;)V",
            &[JValue::Object(&JObject::from(action))],
        )?;
        let text = env.new_string(uri)?;
        let parsed = env
            .call_static_method(
                "android/net/Uri",
                "parse",
                "(Ljava/lang/String;)Landroid/net/Uri;",
                &[JValue::Object(&JObject::from(text))],
            )?
            .l()?;
        env.call_method(
            &intent,
            "setData",
            "(Landroid/net/Uri;)Landroid/content/Intent;",
            &[JValue::Object(&parsed)],
        )?;
        if let Some(mime) = mime {
            let text = env.new_string(mime)?;
            env.call_method(
                &intent,
                "setType",
                "(Ljava/lang/String;)Landroid/content/Intent;",
                &[JValue::Object(&JObject::from(text))],
            )?;
        }
        env.call_method(
            &intent,
            "addFlags",
            "(I)Landroid/content/Intent;",
            &[JValue::Int(FLAG_ACTIVITY_NEW_TASK)],
        )?;
        env.call_method(
            &context,
            "startActivity",
            "(Landroid/content/Intent;)V",
            &[JValue::Object(&intent)],
        )?;
        Ok(())
    }

    /// `ActivityInfo` 的方向常量：竖屏传感器 / 横屏传感器 / 未指定。
    const SCREEN_ORIENTATION_SENSOR_LANDSCAPE: jint = 6;
    const SCREEN_ORIENTATION_SENSOR_PORTRAIT: jint = 7;
    const SCREEN_ORIENTATION_UNSPECIFIED: jint = -1;
    /// Kotlin 宿主 Activity（`packaging/android/kotlin/dev/pholix/app/PholixActivity.kt`）。
    const ACTIVITY_NAME: &str = "dev.pholix.app.PholixActivity";
    const ACTIVITY_SIG: &str = "Ldev/pholix/app/PholixActivity;";

    pub(super) fn set_orientation(landscape: Option<bool>) -> Result<(), PlatformError> {
        let vm = vm().map_err(|error| error.to_string())?;
        let mut env = vm
            .attach_current_thread()
            .map_err(|error| format!("JNI 附加失败：{error}"))?;
        let result = request_orientation(&mut env, landscape);
        if result.is_err() {
            clear_java_exception(&mut env);
        }
        result.map_err(|error| PlatformError::new(format!("无法切换屏幕方向：{error}")))
    }

    /// 取 `PholixActivity.current`。
    ///
    /// 原生线程上的 `FindClass` 走系统类加载器，找不到应用类；从进程级 Application
    /// 上下文取它自己的 ClassLoader 再 loadClass，任何线程都能拿到 PholixActivity。
    pub(crate) fn activity<'local>(
        env: &mut JNIEnv<'local>,
    ) -> Result<JObject<'local>, BridgeError> {
        let context = application(env)?;
        let loader = env
            .call_method(&context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?
            .l()?;
        let name = env.new_string(ACTIVITY_NAME)?;
        let class = env
            .call_method(
                &loader,
                "loadClass",
                "(Ljava/lang/String;)Ljava/lang/Class;",
                &[JValue::Object(&name)],
            )?
            .l()?;
        let class = JClass::from(class);
        let activity = env.get_static_field(&class, "current", ACTIVITY_SIG)?.l()?;
        if activity.is_null() {
            return Err(BridgeError::Message(
                "Android 宿主 Activity 尚未就绪".to_owned(),
            ));
        }
        Ok(activity)
    }

    fn request_orientation(
        env: &mut JNIEnv<'_>,
        landscape: Option<bool>,
    ) -> Result<(), BridgeError> {
        let activity = activity(env)?;
        let mode = match landscape {
            Some(true) => SCREEN_ORIENTATION_SENSOR_LANDSCAPE,
            Some(false) => SCREEN_ORIENTATION_SENSOR_PORTRAIT,
            None => SCREEN_ORIENTATION_UNSPECIFIED,
        };
        env.call_method(
            &activity,
            "setRequestedOrientation",
            "(I)V",
            &[JValue::Int(mode)],
        )?;
        Ok(())
    }

    /// API 30+ 走 `WindowInsetsController.hide(systemBars|displayCutout)`；
    /// 旧版本走 `View.setSystemUiVisibility`（标志由 [`super::legacy_system_bar_flags`] 计算）。
    pub(super) fn set_system_bars_hidden(hidden: bool) -> Result<(), PlatformError> {
        let vm = vm().map_err(|error| error.to_string())?;
        let mut env = vm
            .attach_current_thread()
            .map_err(|error| format!("JNI 附加失败：{error}"))?;
        let result = apply_system_bars(&mut env, hidden);
        if result.is_err() {
            clear_java_exception(&mut env);
        }
        result.map_err(|error| PlatformError::new(format!("无法切换系统栏可见性：{error}")))
    }

    fn apply_system_bars(env: &mut JNIEnv<'_>, hidden: bool) -> Result<(), BridgeError> {
        /// `WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE`。
        const TRANSIENT_BARS_BY_SWIPE: jint = 2;
        /// `WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS`：状态栏图标用深色。
        const APPEARANCE_LIGHT_STATUS_BARS: jint = 8;
        /// `android.graphics.Color.TRANSPARENT`。
        const TRANSPARENT: jint = 0;
        let activity = activity(env)?;
        let window = env
            .call_method(&activity, "getWindow", "()Landroid/view/Window;", &[])?
            .l()?;
        let sdk = env
            .get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?
            .i()?;
        if sdk >= 30 {
            let controller = env
                .call_method(
                    &window,
                    "getInsetsController",
                    "()Landroid/view/WindowInsetsController;",
                    &[],
                )?
                .l()?;
            if controller.is_null() {
                return Err(BridgeError::Message(
                    "窗口还没有 InsetsController".to_owned(),
                ));
            }
            let types = env.find_class("android/view/WindowInsets$Type")?;
            let bars = env
                .call_static_method(&types, "systemBars", "()I", &[])?
                .i()?;
            let cutout = env
                .call_static_method(&types, "displayCutout", "()I", &[])?
                .i()?;
            let mask = bars | cutout;
            let method = if hidden { "hide" } else { "show" };
            env.call_method(&controller, method, "(I)V", &[JValue::Int(mask)])?;
            if hidden {
                env.call_method(
                    &controller,
                    "setSystemBarsBehavior",
                    "(I)V",
                    &[JValue::Int(TRANSIENT_BARS_BY_SWIPE)],
                )?;
            } else {
                // 退出全屏要把状态栏「颜色与图标明暗」也还原：只 show 的话，
                // 系统栏仍是全屏时的深色底，回到浅色页面会留一条黑边。
                // 透明底色让页面背景透上来；图标转深色（浅色页面才看得清）。
                env.call_method(
                    &window,
                    "setStatusBarColor",
                    "(I)V",
                    &[JValue::Int(TRANSPARENT)],
                )?;
                env.call_method(
                    &controller,
                    "setSystemBarsAppearance",
                    "(II)V",
                    &[
                        JValue::Int(APPEARANCE_LIGHT_STATUS_BARS),
                        JValue::Int(APPEARANCE_LIGHT_STATUS_BARS),
                    ],
                )?;
            }
            return Ok(());
        }
        let decor = env
            .call_method(&window, "getDecorView", "()Landroid/view/View;", &[])?
            .l()?;
        let flags = jint::from(super::legacy_system_bar_flags(hidden));
        env.call_method(
            &decor,
            "setSystemUiVisibility",
            "(I)V",
            &[JValue::Int(flags)],
        )?;
        Ok(())
    }

    pub(super) fn install_package(path: &Path) -> Result<(), PlatformError> {
        let file = std::fs::File::open(path).map_err(|error| format!("读取安装包失败：{error}"))?;
        let vm = vm().map_err(|error| error.to_string())?;
        let mut env = vm
            .attach_current_thread()
            .map_err(|error| format!("JNI 附加失败：{error}"))?;
        let result = write_session(&mut env, file);
        if result.is_err() {
            clear_java_exception(&mut env);
        }
        result.map_err(|error| PlatformError::new(format!("安装失败：{error}")))
    }

    fn write_session(env: &mut JNIEnv<'_>, mut file: std::fs::File) -> Result<(), BridgeError> {
        let context = application(env)?;
        let manager = env
            .call_method(
                &context,
                "getPackageManager",
                "()Landroid/content/pm/PackageManager;",
                &[],
            )?
            .l()?;
        let installer = env
            .call_method(
                &manager,
                "getPackageInstaller",
                "()Landroid/content/pm/PackageInstaller;",
                &[],
            )?
            .l()?;
        let params = env.new_object(
            "android/content/pm/PackageInstaller$SessionParams",
            "(I)V",
            &[JValue::Int(MODE_FULL_INSTALL)],
        )?;
        let session = env
            .call_method(
                &installer,
                "createSession",
                "(Landroid/content/pm/PackageInstaller$SessionParams;)I",
                &[JValue::Object(&params)],
            )?
            .i()?;
        let output = env
            .call_method(
                &installer,
                "openWrite",
                "(I)Ljava/io/OutputStream;",
                &[JValue::Int(session)],
            )?
            .l()?;
        let mut buffer = vec![0_u8; CHUNK];
        loop {
            let read = file.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            let bytes = env.byte_array_from_slice(&buffer[..read])?;
            env.call_method(
                &output,
                "write",
                "([B)V",
                &[JValue::Object(&JObject::from(bytes))],
            )?;
        }
        env.call_method(&output, "close", "()V", &[])?;
        let intent = env.new_object("android/content/Intent", "()V", &[])?;
        let pending = env
            .call_static_method(
                "android/app/PendingIntent",
                "getBroadcast",
                "(Landroid/content/Context;ILandroid/content/Intent;I)Landroid/app/PendingIntent;",
                &[
                    JValue::Object(&context),
                    JValue::Int(0),
                    JValue::Object(&intent),
                    JValue::Int(FLAG_IMMUTABLE | FLAG_UPDATE_CURRENT),
                ],
            )?
            .l()?;
        let sender = env
            .call_method(
                &pending,
                "getIntentSender",
                "()Landroid/content/IntentSender;",
                &[],
            )?
            .l()?;
        env.call_method(
            &installer,
            "commit",
            "(ILandroid/content/IntentSender;)V",
            &[JValue::Int(session), JValue::Object(&sender)],
        )?;
        Ok(())
    }

    impl From<BridgeError> for String {
        fn from(error: BridgeError) -> Self {
            error.to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    /// 旧版沉浸式标志：进入全屏时隐藏系统栏并从边缘滑出，退出时恢复边到边布局。
    #[test]
    fn legacy_flags_hide_bars_and_restore_edge_to_edge() {
        let hidden = legacy_system_bar_flags(true);
        assert_eq!(hidden & 0x2, 0x2, "隐藏导航栏");
        assert_eq!(hidden & 0x4, 0x4, "全屏");
        assert_eq!(hidden & 0x1000, 0x1000, "沉浸式粘性");
        let shown = legacy_system_bar_flags(false);
        let layout = 0x1 | 0x200 | 0x400;
        assert_eq!(shown, layout, "退出后只保留边到边布局");
        assert_eq!(shown & (0x2 | 0x4 | 0x1000), 0, "退出后系统栏可见");
    }

    #[test]
    fn rejects_empty_uri() {
        assert!(start_intent("  ", None).is_err());
    }

    #[test]
    fn reports_unsupported_off_android() {
        if cfg!(target_os = "android") {
            return;
        }
        assert_eq!(
            start_intent("https://example.com", None)
                .unwrap_err()
                .message(),
            "当前平台不支持外部拉起"
        );
        assert_eq!(
            install_package(Path::new("/tmp/app.apk"))
                .unwrap_err()
                .message(),
            "当前平台不支持安装 APK"
        );
    }
}

/// Jar 爬虫宿主（`pholix-jar`）需要的 ART 入口：进程 `JavaVM` 与 `Application` 上下文的全局引用。
///
/// # Errors
/// `JNI_OnLoad` 尚未运行、上下文不可用或 JNI 调用失败。
#[cfg(target_os = "android")]
pub fn art_runtime() -> Result<(jni::JavaVM, jni::objects::GlobalRef), String> {
    imp::art_runtime()
}
