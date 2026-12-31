//! `android.*` 宿主原生表：应用上下文、`ActivityThread`、`Build` 等插件在构造/`init` 阶段就会碰的类。
//!
//! 没有 Android 运行时：`Application`/`ActivityThread` 只提供无状态的宿主对象，文件目录
//! 返回固定路径，`PackageManager` 的查询一律返回空。

use dexvm::Context;
use dexvm::vm::object::Native;
use dexvm::vm::value::JValue;
use dexvm::vm::{NatErr, NativeEntry, Vm};

use crate::host::{entry, map_get, map_object, null, set_payload};

const APPLICATION: &str = "Landroid/app/Application;";
const ACTIVITY_THREAD: &str = "Landroid/app/ActivityThread;";
const PACKAGE_NAME: &str = "com.github.tvbox.osc";
const FILES_DIR: &str = "/data/data/com.github.tvbox.osc/files";

/// `android.*` 宿主原生方法。
pub static ANDROID_CONTEXT_NATIVES: &[NativeEntry] = &[
    entry(APPLICATION, "<init>", "()V", true, application_init),
    entry(
        APPLICATION,
        "getApplicationContext",
        "()Landroid/content/Context;",
        true,
        self_ref,
    ),
    entry(
        APPLICATION,
        "getContentResolver",
        "()Landroid/content/ContentResolver;",
        true,
        generic_object,
    ),
    entry(
        APPLICATION,
        "getPackageManager",
        "()Landroid/content/pm/PackageManager;",
        true,
        package_manager,
    ),
    entry(
        APPLICATION,
        "getFilesDir",
        "()Ljava/io/File;",
        true,
        files_dir,
    ),
    entry(
        APPLICATION,
        "getCacheDir",
        "()Ljava/io/File;",
        true,
        cache_dir,
    ),
    entry(
        APPLICATION,
        "getExternalFilesDir",
        "(Ljava/lang/String;)Ljava/io/File;",
        true,
        files_dir,
    ),
    entry(
        APPLICATION,
        "getResources",
        "()Landroid/content/res/Resources;",
        true,
        generic_object,
    ),
    entry(
        APPLICATION,
        "getPackageName",
        "()Ljava/lang/String;",
        true,
        package_name,
    ),
    entry(
        APPLICATION,
        "getSystemService",
        "(Ljava/lang/String;)Ljava/lang/Object;",
        true,
        null,
    ),
    entry(
        APPLICATION,
        "registerActivityLifecycleCallbacks",
        "(Landroid/app/Application$ActivityLifecycleCallbacks;)V",
        true,
        null,
    ),
    entry(
        APPLICATION,
        "unregisterActivityLifecycleCallbacks",
        "(Landroid/app/Application$ActivityLifecycleCallbacks;)V",
        true,
        null,
    ),
    entry(APPLICATION, "onCreate", "()V", true, null),
    entry(
        ACTIVITY_THREAD,
        "currentActivityThread",
        "()Landroid/app/ActivityThread;",
        false,
        activity_thread_current,
    ),
    entry(
        ACTIVITY_THREAD,
        "getApplication",
        "()Landroid/app/Application;",
        true,
        thread_application,
    ),
    entry(
        ACTIVITY_THREAD,
        "getSystemContext",
        "()Landroid/content/Context;",
        true,
        thread_application,
    ),
    entry(
        "Landroid/app/ActivityThread;",
        "currentApplication",
        "()Landroid/app/Application;",
        false,
        application_current,
    ),
    entry(
        "Landroid/os/Build;",
        "toString",
        "()Ljava/lang/String;",
        true,
        null,
    ),
    entry(
        "Landroid/os/Build$VERSION;",
        "toString",
        "()Ljava/lang/String;",
        true,
        null,
    ),
    entry(
        "Landroid/content/Context;",
        "getFilesDir",
        "()Ljava/io/File;",
        true,
        files_dir,
    ),
    entry(
        "Landroid/content/Context;",
        "getCacheDir",
        "()Ljava/io/File;",
        true,
        cache_dir,
    ),
    entry(
        "Landroid/content/Context;",
        "getPackageManager",
        "()Landroid/content/pm/PackageManager;",
        true,
        package_manager,
    ),
    entry(
        "Landroid/content/Context;",
        "getSystemService",
        "(Ljava/lang/String;)Ljava/lang/Object;",
        true,
        null,
    ),
    entry(
        "Landroid/content/Context;",
        "getContentResolver",
        "()Landroid/content/ContentResolver;",
        true,
        generic_object,
    ),
    entry(
        "Landroid/content/pm/PackageManager;",
        "getPackageInfo",
        "(Ljava/lang/String;I)Landroid/content/pm/PackageInfo;",
        true,
        null,
    ),
    entry(
        "Landroid/content/pm/PackageManager;",
        "getInstalledPackages",
        "(I)Ljava/util/List;",
        true,
        null,
    ),
    entry(
        "Landroid/content/pm/PackageManager;",
        "getInstalledApplications",
        "(I)Ljava/util/List;",
        true,
        null,
    ),
];

/// 宿主类之间的继承关系（子类 → 父类描述符）。
static SUPERCLASSES: &[(&str, &str)] = &[(APPLICATION, "Landroid/content/Context;")];

/// `Build`/`Build$VERSION` 的静态字段。
static BUILD_FIELDS: &[(&str, &str, JValue)] = &[("SDK_INT", "I", JValue::Int(23))];

thread_local! {
    /// `currentApplication()` 的单例；DEX 运行时固定在工作线程，线程局部即可。
    static APPLICATION_OBJECT: std::cell::RefCell<Option<JValue>> = const { std::cell::RefCell::new(None) };
}

/// 把 `Application` 挂成 `Context` 子类并填 `Build` 静态字段；`dex.rs` 在注册原生表后调用。
///
/// # Errors
/// 宿主类未注册或类索引无效。
pub fn link(ctx: &mut Context) -> Result<(), String> {
    let vm = ctx.vm();
    for (class, superclass) in SUPERCLASSES {
        let class = vm
            .ensure_class_by_desc(class)
            .map_err(|error| format!("宿主类加载失败（{class}）：{error}"))?;
        let superclass = vm
            .ensure_class_by_desc(superclass)
            .map_err(|error| format!("宿主类加载失败（{superclass}）：{error}"))?;
        let Some(slot) = vm.classes.get_mut(class as usize) else {
            return Err(format!("宿主类索引无效：{class}"));
        };
        slot.superclass = Some(superclass);
    }
    let values = [
        ("MODEL", "Android TV"),
        ("BRAND", "generic"),
        ("MANUFACTURER", "generic"),
        ("DEVICE", "pholix"),
        ("PRODUCT", "pholix"),
        (
            "FINGERPRINT",
            "generic/pholix/pholix:6.0.1/23/pholix:user/release-keys",
        ),
    ];
    let build = vm
        .ensure_class_by_desc("Landroid/os/Build;")
        .map_err(|error| format!("Build 宿主类加载失败：{error}"))?;
    for (name, value) in values {
        let text = vm.alloc_string(value);
        set_static(vm, build, name, "Ljava/lang/String;", text)?;
    }
    let version = vm
        .ensure_class_by_desc("Landroid/os/Build$VERSION;")
        .map_err(|error| format!("Build$VERSION 宿主类加载失败：{error}"))?;
    for (name, ty, value) in BUILD_FIELDS {
        set_static(vm, version, name, ty, *value)?;
    }
    let release = vm.alloc_string("6.0.1");
    set_static(vm, version, "RELEASE", "Ljava/lang/String;", release)?;
    Ok(())
}

fn set_static(vm: &mut Vm, class: u32, name: &str, ty: &str, value: JValue) -> Result<(), String> {
    let name_id = vm.intern(name);
    let ty_id = vm.intern(ty);
    let Some(entry) = vm.classes.get_mut(class as usize) else {
        return Err(format!("宿主类索引无效：{class}"));
    };
    let offset = entry.statics.len() as u32;
    entry.statics.push(value);
    entry.statics_lazy.push(None);
    entry
        .static_fields
        .insert((name_id, ty_id), (class, offset));
    Ok(())
}

type Res = Result<JValue, NatErr>;

fn application_init(vm: &mut Vm, args: &[JValue]) -> Res {
    if let Some(&receiver) = args.first() {
        set_payload(vm, receiver, Native::Map(Vec::new()));
    }
    Ok(JValue::Null)
}

/// 当前 `Application`：首次创建后在线程内复用。
fn application_current(vm: &mut Vm, _args: &[JValue]) -> Res {
    APPLICATION_OBJECT.with(|cell| {
        let mut slot = cell.borrow_mut();
        if let Some(value) = *slot {
            return Ok(value);
        }
        let class = vm
            .ensure_class_by_desc(APPLICATION)
            .map_err(NatErr::Fatal)?;
        let value = JValue::Obj(
            vm.arena
                .alloc(class, Vec::new(), Some(Native::Map(Vec::new()))),
        );
        *slot = Some(value);
        Ok(value)
    })
}

fn self_ref(_vm: &mut Vm, args: &[JValue]) -> Res {
    Ok(args.first().copied().unwrap_or(JValue::Null))
}

fn generic_object(vm: &mut Vm, _args: &[JValue]) -> Res {
    map_object(vm, "Ljava/lang/Object;", Vec::new())
}

fn package_manager(vm: &mut Vm, _args: &[JValue]) -> Res {
    map_object(vm, "Landroid/content/pm/PackageManager;", Vec::new())
}

fn package_name(vm: &mut Vm, _args: &[JValue]) -> Res {
    Ok(vm.alloc_string(PACKAGE_NAME))
}

fn file_object(vm: &mut Vm, path: &str) -> Res {
    vm.alloc_native(
        "Ljava/io/File;",
        Native::File {
            path: path.to_owned(),
        },
    )
    .map_err(NatErr::Fatal)
}

fn files_dir(vm: &mut Vm, _args: &[JValue]) -> Res {
    file_object(vm, FILES_DIR)
}

fn cache_dir(vm: &mut Vm, _args: &[JValue]) -> Res {
    file_object(vm, "/data/data/com.github.tvbox.osc/cache")
}

fn activity_thread_current(vm: &mut Vm, _args: &[JValue]) -> Res {
    let application = application_current(vm, &[])?;
    let key = vm.alloc_string("application");
    map_object(vm, ACTIVITY_THREAD, vec![(key, application)])
}

fn thread_application(vm: &mut Vm, args: &[JValue]) -> Res {
    if let Some(&thread) = args.first()
        && let Some(application) = map_get(vm, thread, "application")
    {
        return Ok(application);
    }
    application_current(vm, args)
}
