//! Android 上的 Jar 爬虫宿主：通过 JNI 把 CatVod `Spider` 交给系统运行时（ART）。
//!
//! 这是 TVBox 生态的原始合同：`DexClassLoader` 加载 JAR → 调用 jar 自带的
//! `com.github.catvod.spider.Init.init(Context)` → `loadClass` + 无参构造 → `init(ext)`，
//! 之后按 `Spider` trait 反射调用。加固 JAR 的壳 dex 会在 `Init.init` 里释放并加载
//! 自己的 `.so`、解密真实 dex——这些都在 ART 里发生，Rust 只负责加载与调用。
//!
//! `JavaVM` 与 `Application` 上下文由根包在启动时用 [`install_runtime`] 注入。

use std::collections::HashMap;

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, LazyLock, Mutex};

use jni::objects::{GlobalRef, JObject, JString, JValue, JValueOwned};
use jni::{JNIEnv, JavaVM};
use sha2::{Digest, Sha256};

use crate::spider::{Arg, Job};

/// 根包注入的进程级运行时。
struct Runtime {
    vm: JavaVM,
    context: GlobalRef,
}

static RUNTIME: LazyLock<Mutex<Option<Arc<Runtime>>>> = LazyLock::new(|| Mutex::new(None));

/// 已加载并初始化过的 JAR，按内容哈希复用（多站点常共用一个 jar）。
static LOADERS: LazyLock<Mutex<HashMap<String, Arc<JarLoader>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// ART 运行时是否已注入。
#[must_use]
pub fn runtime_ready() -> bool {
    lock_runtime().is_ok_and(|slot| slot.is_some())
}

/// 注入 ART 的 `JavaVM` 与 `Application` 上下文（进程级全局引用）；重复注入按第一次为准。
///
/// # Errors
/// 运行时状态锁已损坏。
pub fn install_runtime(vm: JavaVM, context: GlobalRef) -> Result<(), String> {
    let mut slot = lock_runtime()?;
    if slot.is_none() {
        *slot = Some(Arc::new(Runtime { vm, context }));
    }
    Ok(())
}

fn lock_runtime() -> Result<std::sync::MutexGuard<'static, Option<Arc<Runtime>>>, String> {
    RUNTIME
        .lock()
        .map_err(|_| "Android 运行时状态已损坏".to_owned())
}

fn runtime() -> Result<Arc<Runtime>, String> {
    lock_runtime()?
        .clone()
        .ok_or_else(|| "Android 运行时尚未注入".to_owned())
}

fn lock_loaders() -> Result<std::sync::MutexGuard<'static, HashMap<String, Arc<JarLoader>>>, String>
{
    LOADERS.lock().map_err(|_| "JAR 加载器表已损坏".to_owned())
}

/// 一个 JAR 的类来源：`jar` 是我们建的 `DexClassLoader`（壳 dex 在这里）；
/// `classes` 是真正出站点类的那一个——加固壳在 `Init.init` 里自己建 `Init$Loader`，
/// 站点类只存在于它的解密 dex 里，必须经 `Init.getLoader()` 拿到的加载器去取。
struct JarLoader {
    jar: GlobalRef,
    classes: GlobalRef,
}

/// 工作线程入口：与 [`crate::dex::run_dex`] 同一合同。
pub(crate) fn run_art(
    jar: &[u8],
    class: &str,
    init: Option<String>,
    jobs: Receiver<Job>,
    ready: mpsc::Sender<Result<(), String>>,
) {
    let runtime = match runtime() {
        Ok(runtime) => runtime,
        Err(message) => {
            let _ = ready.send(Err(message));
            return;
        }
    };
    let mut guard = match runtime.vm.attach_current_thread() {
        Ok(guard) => guard,
        Err(error) => {
            let _ = ready.send(Err(format!("JNI 附加线程失败：{error}")));
            return;
        }
    };
    let env = &mut *guard;
    let instance = match start(env, &runtime, jar, class, init.as_deref()) {
        Ok(instance) => {
            let _ = ready.send(Ok(()));
            instance
        }
        Err(message) => {
            let _ = ready.send(Err(message));
            return;
        }
    };
    for job in jobs {
        let Job::Call {
            name,
            sig,
            args,
            fallback,
            reply,
        } = job
        else {
            break;
        };
        let framed: Result<Result<String, String>, jni::errors::Error> = env
            .with_local_frame(32, |env| {
                Ok(call(env, &instance, name, sig, &args, fallback))
            });
        let result = framed.unwrap_or_else(|error| Err(format!("JNI 调用失败：{error}")));
        let _ = reply.send(result);
    }
}

/// 加载 JAR（必要时初始化 jar 自带的 `Init`）并创建、初始化插件实例。
fn start(
    env: &mut JNIEnv<'_>,
    runtime: &Runtime,
    jar: &[u8],
    class: &str,
    init: Option<&str>,
) -> Result<GlobalRef, String> {
    let loader = loader(env, runtime, jar)?;
    let class_name = jstring(env, class)?;
    let class = match env
        .call_method(
            &loader.classes,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&class_name)],
        )
        .and_then(|value| value.l())
    {
        Ok(class) => class,
        Err(error) => {
            // 普通 JAR 的壳加载器与我们建的是同一个；不一样且没找到类时退回自己的 `DexClassLoader`。
            let same = std::ptr::eq(
                loader.classes.as_obj().as_raw(),
                loader.jar.as_obj().as_raw(),
            );
            if same {
                return Err(exception_or_jni(env, error, "Java 插件加载失败"));
            }
            let _ = env.exception_clear();
            env.call_method(
                &loader.jar,
                "loadClass",
                "(Ljava/lang/String;)Ljava/lang/Class;",
                &[JValue::Object(&class_name)],
            )
            .and_then(|value| value.l())
            .map_err(|error| exception_or_jni(env, error, "Java 插件加载失败"))?
        }
    };
    let instance = env
        .call_method(&class, "newInstance", "()Ljava/lang/Object;", &[])
        .map_err(|error| exception_or_jni(env, error, "Java 插件构造失败"))?
        .l()
        .map_err(jni_error)?;
    let instance = env
        .new_global_ref(&instance)
        .map_err(|error| format!("Java 插件实例引用创建失败：{error}"))?;
    let Some(extend) = init else {
        return Ok(instance);
    };
    init_instance(env, &runtime.context, &instance, extend)?;
    Ok(instance)
}

/// `init(Context, String)` → `init(String)` → `init()`：按插件实现的那一个调用一次。
fn init_instance(
    env: &mut JNIEnv<'_>,
    context: &GlobalRef,
    instance: &GlobalRef,
    extend: &str,
) -> Result<(), String> {
    let extend = jstring(env, extend)?;
    let with_context = vec![JValue::Object(context.as_obj()), JValue::Object(&extend)];
    let without_context = vec![JValue::Object(&extend)];
    let attempts: [(&str, &[JValue]); 3] = [
        (
            "(Landroid/content/Context;Ljava/lang/String;)V",
            &with_context,
        ),
        ("(Ljava/lang/String;)V", &without_context),
        ("()V", &[]),
    ];
    let mut missing = None;
    for (sig, args) in attempts {
        match env.call_method(instance, "init", sig, args) {
            Ok(_) => return Ok(()),
            Err(error) if is_missing_method(env) => missing = Some(error),
            Err(error) => return Err(exception_or_jni(env, error, "Java 插件 init 失败")),
        }
    }
    Err(match missing {
        Some(error) => format!("Java 插件 init 失败：{error}"),
        None => "Java 插件 init 失败".to_owned(),
    })
}

/// 取或建这个 JAR 的 `DexClassLoader`；首次加载时调用 jar 自带的 `Init.init(Context)`。
fn loader(env: &mut JNIEnv<'_>, runtime: &Runtime, jar: &[u8]) -> Result<Arc<JarLoader>, String> {
    let key = Sha256::digest(jar)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    if let Some(loader) = lock_loaders()?.get(&key) {
        return Ok(Arc::clone(loader));
    }
    let path = store_jar(env, &runtime.context, jar, &key)?;
    let cache = cache_dir(env, &runtime.context)?;
    let parent = env
        .call_method(
            &runtime.context,
            "getClassLoader",
            "()Ljava/lang/ClassLoader;",
            &[],
        )
        .map_err(jni_error)?
        .l()
        .map_err(jni_error)?;
    let path_arg = jstring(env, &path)?;
    let cache_arg = jstring(env, &cache)?;
    let library_search = jstring(env, &cache)?;
    let loader = env
        .new_object(
            "dalvik/system/DexClassLoader",
            "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/ClassLoader;)V",
            &[
                JValue::Object(&path_arg),
                JValue::Object(&cache_arg),
                JValue::Object(&library_search),
                JValue::Object(&parent),
            ],
        )
        .map_err(|error| exception_or_jni(env, error, "Java 插件加载失败"))?;
    let loader = env
        .new_global_ref(&loader)
        .map_err(|error| format!("Java 插件加载器引用创建失败：{error}"))?;
    let classes = init_jar(env, &runtime.context, &loader)?;
    let shared = Arc::new(JarLoader {
        classes,
        jar: loader,
    });
    lock_loaders()?.insert(key, Arc::clone(&shared));
    Ok(shared)
}

/// jar 自带的 `Init.init(Context)`：加固壳在这里加载 `.so`、解密真实 dex。没有 `Init` 类则跳过。
fn init_jar(
    env: &mut JNIEnv<'_>,
    context: &GlobalRef,
    loader: &GlobalRef,
) -> Result<GlobalRef, String> {
    let init_name = jstring(env, "com.github.catvod.spider.Init")?;
    let init = match env.call_method(
        loader,
        "loadClass",
        "(Ljava/lang/String;)Ljava/lang/Class;",
        &[JValue::Object(&init_name)],
    ) {
        Ok(class) => class.l().map_err(jni_error)?,
        Err(_) if is_missing_class(env) => return global(env, loader),
        Err(error) => return Err(exception_or_jni(env, error, "Java 插件加载失败")),
    };
    // 静态方法只能通过 `Class` 对象反射调用：`getMethod("init", Context.class).invoke(null, context)`。
    let context_class = env
        .find_class("android/content/Context")
        .map_err(jni_error)?;
    let parameters = env
        .new_object_array(1, "java/lang/Class", context_class)
        .map_err(jni_error)?;
    let method_name = jstring(env, "init")?;
    let method = env
        .call_method(
            &init,
            "getMethod",
            "(Ljava/lang/String;[Ljava/lang/Class;)Ljava/lang/reflect/Method;",
            &[JValue::Object(&method_name), JValue::Object(&parameters)],
        )
        .map_err(|error| exception_or_jni(env, error, "Java 插件初始化失败（找不到 Init.init）"))?
        .l()
        .map_err(jni_error)?;
    let arguments = env
        .new_object_array(1, "java/lang/Object", context.as_obj())
        .map_err(jni_error)?;
    let receiver = JObject::null();
    env.call_method(
        &method,
        "invoke",
        "(Ljava/lang/Object;[Ljava/lang/Object;)Ljava/lang/Object;",
        &[JValue::Object(&receiver), JValue::Object(&arguments)],
    )
    .map_err(|error| exception_or_jni(env, error, "Java 插件初始化失败（Init.init）"))?;
    // 加固壳在 `Init.init` 里建自己的 `Init$Loader`（override `loadClass`/`findClass` 取解密 dex）。
    // 站点类只存在于解密 dex，必须走它；普通 JAR 没有 `getLoader` 时退回我们建的加载器。
    let init_object: jni::objects::JObject<'_> = init;
    let init_class = jni::objects::JClass::from(init_object);
    let guard = env
        .call_static_method(&init_class, "getLoader", "()Ljava/lang/ClassLoader;", &[])
        .ok()
        .and_then(|value| value.l().ok())
        .filter(|object| !object.is_null());
    let _ = env.exception_clear();
    match guard {
        Some(guard) => env
            .new_global_ref(&guard)
            .map_err(|error| format!("Java 插件类加载器引用创建失败：{error}")),
        None => global(env, loader),
    }
}

/// 给同一个对象再建一个全局引用（`GlobalRef` 不能 clone，`Arc` 之外需要独立持有时用它）。
fn global<'local>(env: &mut JNIEnv<'local>, object: &GlobalRef) -> Result<GlobalRef, String> {
    env.new_global_ref(object.as_obj())
        .map_err(|error| format!("Java 引用创建失败：{error}"))
}

/// 把 JAR 写到 code cache 并设为只读：targetSdk 34+ 要求动态加载的 dex 文件不可写。
fn store_jar(
    env: &mut JNIEnv<'_>,
    context: &GlobalRef,
    jar: &[u8],
    key: &str,
) -> Result<String, String> {
    let dir = PathBuf::from(format!("{}/pholix-jar", cache_dir(env, context)?));
    std::fs::create_dir_all(&dir).map_err(|error| format!("JAR 缓存目录创建失败：{error}"))?;
    let path = dir.join(format!("{key}.jar"));
    if !path.exists() {
        std::fs::write(&path, jar).map_err(|error| format!("JAR 缓存写入失败：{error}"))?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444))
            .map_err(|error| format!("JAR 缓存设为只读失败：{error}"))?;
    }
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| "JAR 缓存路径不是 UTF-8".to_owned())
}

fn cache_dir(env: &mut JNIEnv<'_>, context: &GlobalRef) -> Result<String, String> {
    let dir = env
        .call_method(context, "getCodeCacheDir", "()Ljava/io/File;", &[])
        .or_else(|_| env.call_method(context, "getFilesDir", "()Ljava/io/File;", &[]))
        .map_err(jni_error)?
        .l()
        .map_err(jni_error)?;
    let path = env
        .call_method(&dir, "getAbsolutePath", "()Ljava/lang/String;", &[])
        .map_err(jni_error)?
        .l()
        .map_err(jni_error)?;
    text_of(env, &path)
}

fn call(
    env: &mut JNIEnv<'_>,
    instance: &GlobalRef,
    name: &str,
    sig: &str,
    args: &[Arg],
    fallback: &str,
) -> Result<String, String> {
    let objects = Args::new(env, args)?;
    let values = objects.values();
    match env.call_method(instance, name, sig, &values) {
        Ok(value) => Ok(match value {
            JValueOwned::Object(object) if !object.is_null() => text_of(env, &object)?,
            JValueOwned::Object(_) => String::new(),
            other => format!("{other:?}"),
        }),
        Err(_) if is_missing_method(env) => Ok(fallback.to_owned()),
        Err(error) => Err(exception_or_jni(
            env,
            error,
            &format!("Java 插件 {name} 失败"),
        )),
    }
}

/// 一次调用的 JNI 实参：对象由本容器持有，[`Args::values`] 产出的 `JValue` 只是借用，
/// 容器必须活得比调用长。
enum Owned<'local> {
    Object(JObject<'local>),
    Bool(bool),
}

struct Args<'local>(Vec<Owned<'local>>);

impl<'local> Args<'local> {
    fn new(env: &mut JNIEnv<'local>, args: &[Arg]) -> Result<Self, String> {
        let owned = args
            .iter()
            .map(|arg| match arg {
                Arg::Str(text) => jstring(env, text).map(Owned::Object),
                Arg::Bool(flag) => Ok(Owned::Bool(*flag)),
                Arg::List(items) => string_list(env, items).map(Owned::Object),
                Arg::Map(map) => string_map(env, map).map(Owned::Object),
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Self(owned))
    }

    fn values(&self) -> Vec<JValue<'_, '_>> {
        self.0
            .iter()
            .map(|owned| match owned {
                Owned::Object(object) => JValue::Object(object),
                Owned::Bool(flag) => JValue::Bool(u8::from(*flag)),
            })
            .collect()
    }
}

fn string_list<'local>(
    env: &mut JNIEnv<'local>,
    items: &[String],
) -> Result<JObject<'local>, String> {
    let list = env
        .new_object("java/util/ArrayList", "()V", &[])
        .map_err(jni_error)?;
    for item in items {
        let item = jstring(env, item)?;
        env.call_method(
            &list,
            "add",
            "(Ljava/lang/Object;)Z",
            &[JValue::Object(&item)],
        )
        .map_err(jni_error)?;
    }
    Ok(list)
}

fn string_map<'local>(
    env: &mut JNIEnv<'local>,
    map: &std::collections::BTreeMap<String, String>,
) -> Result<JObject<'local>, String> {
    let table = env
        .new_object("java/util/HashMap", "()V", &[])
        .map_err(jni_error)?;
    for (key, value) in map {
        let key = jstring(env, key)?;
        let value = jstring(env, value)?;
        env.call_method(
            &table,
            "put",
            "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
            &[JValue::Object(&key), JValue::Object(&value)],
        )
        .map_err(jni_error)?;
    }
    Ok(table)
}

/// Java 字符串，以 `JObject` 形式返回，可直接作 `JValue::Object` 实参。
fn jstring<'local>(env: &mut JNIEnv<'local>, text: &str) -> Result<JObject<'local>, String> {
    Ok(env.new_string(text).map_err(jni_error)?.into())
}

/// 任意对象的文本形式（`String` 原样，其它走 `toString()`）；`null` 返回空串。
fn text_of(env: &mut JNIEnv<'_>, object: &JObject<'_>) -> Result<String, String> {
    if object.is_null() {
        return Ok(String::new());
    }
    let text = env
        .call_method(object, "toString", "()Ljava/lang/String;", &[])
        .map_err(jni_error)?
        .l()
        .map_err(jni_error)?;
    let text: JString = text.into();
    let text = env.get_string(&text).map_err(jni_error)?;
    Ok(text.into())
}

/// 取出并清掉当前挂起的 Java 异常，返回 `(类名, message)`。
///
/// 先 `ExceptionClear` 再读对象：JNI 不允许在异常挂起时调用大多数函数。
fn take_exception(env: &mut JNIEnv<'_>) -> Option<(String, String)> {
    let throwable = env.exception_occurred().ok()?;
    if throwable.is_null() {
        return None;
    }
    let _ = env.exception_clear();
    let throwable: JObject = throwable.into();
    let throwable = invocation_cause(env, &throwable).unwrap_or(throwable);
    let class = env
        .call_method(&throwable, "getClass", "()Ljava/lang/Class;", &[])
        .ok()?
        .l()
        .ok()?;
    let class = text_of(env, &class).ok()?;
    let message = env
        .call_method(&throwable, "getMessage", "()Ljava/lang/String;", &[])
        .ok()
        .and_then(|value| value.l().ok())
        .and_then(|message| text_of(env, &message).ok())
        .unwrap_or_default();
    Some((class, message))
}

/// 反射调用抛出的 `InvocationTargetException` 里的真实异常；其它情况返回 `None`。
fn invocation_cause<'local>(
    env: &mut JNIEnv<'local>,
    throwable: &JObject<'local>,
) -> Option<JObject<'local>> {
    let wrapped = env
        .call_method(throwable, "getClass", "()Ljava/lang/Class;", &[])
        .ok()
        .and_then(|class| class.l().ok())
        .and_then(|class| text_of(env, &class).ok())
        .is_some_and(|class| class.ends_with("InvocationTargetException"));
    if !wrapped {
        return None;
    }
    env.call_method(throwable, "getCause", "()Ljava/lang/Throwable;", &[])
        .ok()
        .and_then(|cause| cause.l().ok())
        .filter(|cause| !cause.is_null())
}

/// 把一次失败的 JNI 调用变成可读文本；有 Java 异常时用异常的类名与 message。
fn exception_or_jni(env: &mut JNIEnv<'_>, error: jni::errors::Error, context: &str) -> String {
    match take_exception(env) {
        Some((class, message)) if message.is_empty() => format!("{context}：{class}"),
        Some((class, message)) => format!("{context}：{class}: {message}"),
        None => format!("{context}：{error}"),
    }
}

fn jni_error(error: jni::errors::Error) -> String {
    error.to_string()
}

fn is_missing_method(env: &mut JNIEnv<'_>) -> bool {
    pending_is(env, &["NoSuchMethodError"])
}

fn is_missing_class(env: &mut JNIEnv<'_>) -> bool {
    pending_is(env, &["ClassNotFoundException", "NoClassDefFoundError"])
}

/// 挂起的异常是否是这些类之一；无论是不是都把异常清掉。
fn pending_is(env: &mut JNIEnv<'_>, names: &[&str]) -> bool {
    take_exception(env).is_some_and(|(class, _)| names.iter().any(|name| class.ends_with(name)))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn runtime_is_required_before_loading() {
        assert!(runtime().is_err());
    }
}
