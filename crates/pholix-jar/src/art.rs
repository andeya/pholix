//! Android 上的 Jar 爬虫宿主：通过 JNI 把 CatVod `Spider` 交给系统运行时（ART）。
//!
//! 这是 TVBox 生态的原始合同：`DexClassLoader` 加载 JAR → 调用 jar 自带的
//! `com.github.catvod.spider.Init.init(Context)` → `loadClass` + 无参构造 → `init(ext)`，
//! 之后按 `Spider` trait 反射调用。加固 JAR 的壳 dex 会在 `Init.init` 里释放并加载
//! 自己的 `.so`、解密真实 dex——这些都在 ART 里发生，Rust 只负责加载与调用。
//!
//! `JavaVM` 与 `Application` 上下文由根包在启动时用 [`install_runtime`] 注入。

use std::collections::HashMap;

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

/// 宿主 API dex（`com.github.catvod.crawler.Spider` 等）的进程级加载器。
///
/// CatVod 系客户端由 APK 提供这些类并作为 JAR `DexClassLoader` 的父加载器；
/// 我们不打包 Java 类，改为内嵌一份最小 API dex，用 `InMemoryDexClassLoader` 打开。
static API_LOADER: LazyLock<Mutex<Option<GlobalRef>>> = LazyLock::new(|| Mutex::new(None));

/// 取宿主 API 加载器（首次调用时建，之后复用）。
fn api_loader(env: &mut JNIEnv<'_>, runtime: &Runtime) -> Result<GlobalRef, String> {
    let mut slot = API_LOADER
        .lock()
        .map_err(|_| "宿主 API 加载器表已损坏".to_owned())?;
    if let Some(loader) = slot.as_ref() {
        return Ok(loader.clone());
    }
    let dex = include_bytes!("../api/catvod-api.dex");
    let bytes_len = dex.len();
    let bytes = env
        .byte_array_from_slice(dex)
        .map_err(|error| format!("宿主 API dex 复制失败：{error}"))?;
    // `InMemoryDexClassLoader` 要求直接缓冲：先分配再拷入，最后把位置归零。
    let length = i32::try_from(bytes_len).map_err(|_| "宿主 API dex 过大".to_owned())?;
    let buffer = env
        .call_static_method(
            "java/nio/ByteBuffer",
            "allocateDirect",
            "(I)Ljava/nio/ByteBuffer;",
            &[JValue::Int(length)],
        )
        .map_err(|error| exception_or_jni(env, error, "宿主 API dex 缓冲分配失败"))?
        .l()
        .map_err(jni_error)?;
    env.call_method(
        &buffer,
        "put",
        "([B)Ljava/nio/ByteBuffer;",
        &[JValue::Object(&bytes)],
    )
    .map_err(|error| exception_or_jni(env, error, "宿主 API dex 拷贝失败"))?;
    env.call_method(
        &buffer,
        "position",
        "(I)Ljava/nio/ByteBuffer;",
        &[JValue::Int(0)],
    )
    .map_err(|error| exception_or_jni(env, error, "宿主 API dex 缓冲复位失败"))?;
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
    let loader = env
        .new_object(
            "dalvik/system/InMemoryDexClassLoader",
            "(Ljava/nio/ByteBuffer;Ljava/lang/ClassLoader;)V",
            &[JValue::Object(&buffer), JValue::Object(&parent)],
        )
        .map_err(|error| exception_or_jni(env, error, "宿主 API dex 加载失败"))?;
    let loader = env
        .new_global_ref(&loader)
        .map_err(|error| format!("宿主 API 加载器引用创建失败：{error}"))?;
    *slot = Some(loader.clone());
    Ok(loader)
}

/// 已加载并初始化过的 JAR，按内容哈希复用（多站点常共用一个 jar）。
static LOADERS: LazyLock<Mutex<HashMap<String, Arc<JarLoader>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// 加固壳初始化会改动共享的 cache 目录，建加载器与 `Init.init` 必须串行（见 `loader`）。
static INIT_LOCK: Mutex<()> = Mutex::new(());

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
    /// jar 自带的 `Init` 类（加固壳）；有它才能走 `Init.getSpider(name)` 这条入口。
    init: Option<GlobalRef>,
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
    // 加载与反射调用要建几十个局部引用（`Args`、类对象、字符串），放在一帧里随帧释放，
    // 避免长驻工作线程的局部引用表一直增长（ART 到上限会抛 `Failed to allocate local reference`）。
    let started: Result<Result<GlobalRef, String>, jni::errors::Error> = env
        .with_local_frame(128, |env| {
            Ok(start(env, &runtime, jar, class, init.as_deref()))
        });
    let instance = match started {
        Ok(Ok(instance)) => {
            let _ = ready.send(Ok(()));
            instance
        }
        Ok(Err(message)) => {
            record(env, &runtime.context, &format!("start {class}: {message}"));
            let _ = ready.send(Err(message));
            return;
        }
        Err(error) => {
            let message = format!("JNI 局部引用帧失败：{error}");
            record(env, &runtime.context, &format!("start {class}: {message}"));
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
    let handle = loader(env, runtime, jar)?;
    match spawn(env, runtime, &handle, class, init) {
        Ok(instance) => Ok(instance),
        Err(first) => {
            if handle.init.is_none() {
                return Err(first);
            }
            // 加固壳的解密产物会坏在进程被杀、并发写 `.so` 之后：此时 `Init.getSpider` 恒为 null，
            // 手动清应用数据能恢复。把这一步做成自愈：丢掉壳缓存与加载器，重建一次再试。
            reset_shell(env, runtime, jar)?;
            let loader = loader(env, runtime, jar)?;
            spawn(env, runtime, &loader, class, init)
                .map_err(|error| format!("{first}；重置加固壳缓存后重试：{error}"))
        }
    }
}

/// 取一个插件实例：先按 JAR 自己的加载器实例化（壳的 Guard 构造器会自己向壳要实例），
/// 失败再回落到壳的 `Init.getSpider` 入口；两者都不行才算这个站点起不来。
fn spawn(
    env: &mut JNIEnv<'_>,
    runtime: &Runtime,
    loader: &JarLoader,
    class: &str,
    init: Option<&str>,
) -> Result<GlobalRef, String> {
    let instance = match instantiate_by_class(env, loader, class) {
        Ok(instance) => instance,
        Err(error) => match loader
            .init
            .as_ref()
            .and_then(|frame_init| spider_from_init(env, &runtime.context, frame_init, class))
        {
            Some(instance) => instance,
            None => return Err(error),
        },
    };
    let Some(extend) = init else {
        return Ok(instance);
    };
    init_instance(env, &runtime.context, &instance, extend)?;
    Ok(instance)
}

/// 丢掉加固壳的解密产物与对应加载器，让下一次 `loader()` 重新走 `Init.init`。
fn reset_shell(env: &mut JNIEnv<'_>, runtime: &Runtime, jar: &[u8]) -> Result<(), String> {
    lock_loaders()?.remove(&digest_key(jar));
    let cache = code_cache_dir(env, &runtime.context)?;
    let sharedb = PathBuf::from(cache).join("sharedb");
    match std::fs::remove_dir_all(&sharedb) {
        Ok(()) => {
            record(
                env,
                &runtime.context,
                &format!("加固壳缓存已重置：{}", sharedb.display()),
            );
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("加固壳缓存重置失败：{error}")),
    }
}

/// 用 JAR 自己的 `DexClassLoader` 加载站点类并构造实例；那里找不到才用壳的解密加载器。
///
/// 这个顺序不是风格问题：加固壳的原生 `getSpider` 按类所属加载器找实例，
/// 先用壳内部加载器解析类就永远拿不到实例（见 [`start`] 的注释）。
fn instantiate_by_class(
    env: &mut JNIEnv<'_>,
    loader: &JarLoader,
    class: &str,
) -> Result<GlobalRef, String> {
    let class_name = jstring(env, class)?;
    let class = match env
        .call_method(
            &loader.jar,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&class_name)],
        )
        .and_then(|value| value.l())
    {
        Ok(class) => class,
        Err(error) => {
            // 普通 JAR 的壳加载器与我们建的是同一个对象（两个全局引用的指针不同，只能按对象比）；
            // 同一个还找不到，就是真的找不到，不用再试一遍。
            let same = match env.is_same_object(&loader.jar, &loader.classes) {
                Ok(same) => same,
                Err(_) => {
                    let _ = env.exception_clear();
                    false
                }
            };
            if same {
                return Err(exception_or_jni(env, error, "Java 插件加载失败"));
            }
            let _ = env.exception_clear();
            env.call_method(
                &loader.classes,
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
    env.new_global_ref(&instance)
        .map_err(|error| format!("Java 插件实例引用创建失败：{error}"))
}

/// 经加固壳自己的 `Init.getSpider(类名)` 取实例；没有这个方法或调用失败时返回 `None`。
///
/// 用反射取方法而不是 JNI 签名：壳 `getSpider` 的返回类型是 CatVod 的 `Spider`，
/// 我们不需要把那个类加载起来才能调用它。
fn spider_from_init(
    env: &mut JNIEnv<'_>,
    context: &GlobalRef,
    init: &GlobalRef,
    class: &str,
) -> Option<GlobalRef> {
    let context_class = env.find_class("java/lang/String").ok()?;
    let parameters = env
        .new_object_array(1, "java/lang/Class", context_class)
        .ok()?;
    let method_name = jstring(env, "getSpider").ok()?;
    let method = match env
        .call_method(
            init,
            "getMethod",
            "(Ljava/lang/String;[Ljava/lang/Class;)Ljava/lang/reflect/Method;",
            &[JValue::Object(&method_name), JValue::Object(&parameters)],
        )
        .and_then(|value| value.l())
    {
        Ok(method) => method,
        Err(_) => {
            let _ = env.exception_clear();
            return None;
        }
    };
    let simple = class.rsplit('.').next().unwrap_or(class);
    for name in [simple, class] {
        let argument = jstring(env, name).ok()?;
        let arguments = env
            .new_object_array(1, "java/lang/Object", &argument)
            .ok()?;
        let receiver = JObject::null();
        let outcome = env
            .call_method(
                &method,
                "invoke",
                "(Ljava/lang/Object;[Ljava/lang/Object;)Ljava/lang/Object;",
                &[JValue::Object(&receiver), JValue::Object(&arguments)],
            )
            .and_then(|value| value.l());
        match outcome {
            Ok(object) if !object.is_null() => {
                if let Ok(instance) = env.new_global_ref(&object) {
                    if cfg!(debug_assertions) {
                        record(env, context, &format!("getSpider({name}) 成功"));
                    }
                    return Some(instance);
                }
            }
            _ => {
                if cfg!(debug_assertions) {
                    let shown = take_exception(env).map_or_else(
                        || "null".to_owned(),
                        |(kind, message)| format!("{kind}：{message}"),
                    );
                    record(env, context, &format!("getSpider({name}) 失败：{shown}"));
                } else {
                    let _ = env.exception_clear();
                }
            }
        }
    }
    None
}

/// `init(Context, String)` → `init(String)` → `init()`：按插件实现的那一个调用一次。
///
/// CatVod 的 `init` 是可选的（基类默认空实现，插件可完全不声明）：三个签名都不存在时
/// 视为不需要初始化，直接放行；只有签名存在而抛异常才算失败。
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
    for (sig, args) in attempts {
        match env.call_method(instance, "init", sig, args) {
            Ok(_) => return Ok(()),
            // 先取异常再判类型：`pending_is` 会把异常清掉，先判就丢掉了 init 抛出的真实原因。
            Err(error) => match take_exception(env) {
                Some((class, _)) if class.ends_with("NoSuchMethodError") => {}
                Some((class, message)) if message.is_empty() => {
                    return Err(format!("Java 插件 init{sig} 失败：{class}"));
                }
                Some((class, message)) => {
                    return Err(format!("Java 插件 init{sig} 失败：{class}: {message}"));
                }
                None => return Err(format!("Java 插件 init{sig} 失败：{error}")),
            },
        }
    }
    // 三个签名都没有：插件不需要初始化（TVBox 的 `init` 本来就是可选的）。
    debug_class(env, context, instance, "init");
    Ok(())
}

/// debug 构建里把实例的类名写进日志：`init` 全落空时靠它判断拿到的是什么对象。
fn debug_class(env: &mut JNIEnv<'_>, context: &GlobalRef, instance: &GlobalRef, stage: &str) {
    if !cfg!(debug_assertions) {
        return;
    }
    let name = env
        .call_method(instance, "getClass", "()Ljava/lang/Class;", &[])
        .and_then(|value| value.l())
        .and_then(|class| {
            env.call_method(&class, "getName", "()Ljava/lang/String;", &[])
                .and_then(|value| value.l())
        })
        .ok()
        .and_then(|name| text_of(env, &name).ok());
    let _ = env.exception_clear();
    record(
        env,
        context,
        &format!("{stage}: 实例类 = {}", name.as_deref().unwrap_or("?")),
    );
}

/// JAR 内容哈希（十六进制）：加载器与磁盘缓存的键。
fn digest_key(jar: &[u8]) -> String {
    let digest = Sha256::digest(jar);
    let mut key = String::with_capacity(64);
    for byte in digest {
        let _ = std::fmt::Write::write_fmt(&mut key, format_args!("{byte:02x}"));
    }
    key
}

/// 取或建这个 JAR 的 `DexClassLoader`；首次加载时调用 jar 自带的 `Init.init(Context)`。
fn loader(env: &mut JNIEnv<'_>, runtime: &Runtime, jar: &[u8]) -> Result<Arc<JarLoader>, String> {
    // 内容哈希是缓存键：同一个 jar 的多个站点共用一个加载器，换 jar 也不复用旧文件。
    let key = digest_key(jar);
    if let Some(loader) = lock_loaders()?.get(&key) {
        return Ok(Arc::clone(loader));
    }
    // 加固壳 `DexNative.<clinit>` 会先删 `<cache>/.ftyfnw*`、再写自己的 `.so`、再 `System.load`。
    // 两个 jar 并发初始化就会互相删掉对方刚写出的 `.so`，表现为 `dlopen failed … not found`；
    // 所以「建加载器 + Init.init」必须串行。
    let _serial = INIT_LOCK
        .lock()
        .map_err(|_| "JAR 初始化锁已损坏".to_owned())?;
    if let Some(loader) = lock_loaders()?.get(&key) {
        return Ok(Arc::clone(loader));
    }
    let path = store_jar(env, &runtime.context, jar, &key)?;
    // 加固壳用 `getResourceAsStream("assets/…so")` 取自己的库：ART 的 `DexPathList` 会按
    // zip 条目命中（实测不需要把 assets 解出来并进 dexPath，那样反而污染壳的路径推断）。
    let dex_path = path.clone();
    // 优化目录、库搜索路径都取自 jar 所在目录：壳按这些路径写自己的库与 dex。
    let cache = PathBuf::from(&path)
        .parent()
        .and_then(|dir| dir.to_str())
        .map(str::to_owned)
        .ok_or_else(|| "JAR 缓存目录不是 UTF-8".to_owned())?;
    // 父加载器必须能提供 `com.github.catvod.crawler.Spider`（见 [`api_loader`]）。
    let parent = api_loader(env, runtime)?;
    let path_arg = jstring(env, &dex_path)?;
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
                JValue::Object(parent.as_obj()),
            ],
        )
        .map_err(|error| exception_or_jni(env, error, "Java 插件加载失败"))?;
    let loader = env
        .new_global_ref(&loader)
        .map_err(|error| format!("Java 插件加载器引用创建失败：{error}"))?;
    let classes = init_jar(env, &runtime.context, &loader)?;
    if let Some(init) = classes.1.as_ref()
        && adopt_shared_artifact(env, &runtime.context, init)?
    {
        // 重新初始化后 `Init.loader()` 已指向存在的产物，这里不需要额外动作。
    }
    if cfg!(debug_assertions) {
        export_decrypted(env, &runtime.context);
        if let Some(init) = classes.1.as_ref() {
            probe_shell(env, &runtime.context, init);
        }
    }
    let shared = Arc::new(JarLoader {
        classes: classes.0,
        jar: loader,
        init: classes.1,
    });
    lock_loaders()?.insert(key, Arc::clone(&shared));
    Ok(shared)
}

/// 反射调用加固壳的静态 `Init.init(Context)`；失败按 Java 异常原文上报。
fn invoke_shell_init(
    env: &mut JNIEnv<'_>,
    context: &GlobalRef,
    init: &JObject<'_>,
) -> Result<(), String> {
    let context_class = env
        .find_class("android/content/Context")
        .map_err(jni_error)?;
    let parameters = env
        .new_object_array(1, "java/lang/Class", context_class)
        .map_err(jni_error)?;
    let method_name = jstring(env, "init")?;
    let method = env
        .call_method(
            init,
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
    Ok(())
}

/// 壳把解密 dex 写到 `cacheDir/sharedb` 而加载器指向 `codeCacheDir/sharedb` 时，
/// 把文件搬过去并重新初始化一次，让 `Init.loader()` 指向真实存在的产物。
fn adopt_shared_artifact(
    env: &mut JNIEnv<'_>,
    context: &GlobalRef,
    init: &GlobalRef,
) -> Result<bool, String> {
    let code = PathBuf::from(code_cache_dir(env, context)?)
        .join("sharedb")
        .join("config.jar");
    if code.exists() {
        return Ok(false);
    }
    let cached = PathBuf::from(cache_dir(env, context)?)
        .join("sharedb")
        .join("config.jar");
    if !cached.exists() {
        return Ok(false);
    }
    if let Some(parent) = code.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("加固壳产物目录创建失败：{error}"))?;
    }
    std::fs::copy(&cached, &code).map_err(|error| format!("加固壳产物搬移失败：{error}"))?;
    record(env, context, "加固壳产物搬移到 codeCacheDir 并重新初始化");
    invoke_shell_init(env, context, init.as_obj())?;
    Ok(true)
}

/// jar 自带的 `Init.init(Context)`：加固壳在这里加载 `.so`、解密真实 dex。没有 `Init` 类则跳过。
fn init_jar(
    env: &mut JNIEnv<'_>,
    context: &GlobalRef,
    loader: &GlobalRef,
) -> Result<(GlobalRef, Option<GlobalRef>), String> {
    let init_name = jstring(env, "com.github.catvod.spider.Init")?;
    let init = match env.call_method(
        loader,
        "loadClass",
        "(Ljava/lang/String;)Ljava/lang/Class;",
        &[JValue::Object(&init_name)],
    ) {
        Ok(class) => class.l().map_err(jni_error)?,
        Err(_) if is_missing_class(env) => return Ok((global(env, loader)?, None)),
        Err(error) => return Err(exception_or_jni(env, error, "Java 插件加载失败")),
    };
    invoke_shell_init(env, context, &init)?;
    // 加固壳在 `Init.init` 里建自己的 `Init$Loader`（override `loadClass`/`findClass` 取解密 dex）。
    // 站点类只存在于解密 dex，必须走它。访问器各版本不同：CatVod 用 `getLoader`，
    // fty 系加固用 `loader`（`DexClassLoader`）/`classLoader`；都没有才退回我们建的加载器。
    let init_class = jni::objects::JClass::from(init);
    // JNI 按声明的完整签名查找方法：`loader()` 声明的是 `DexClassLoader`，
    // 用 `ClassLoader` 去取会得到 NoSuchMethodError，所以逐个配对真实签名。
    let sources: [(&str, &str); 3] = [
        ("getLoader", "()Ljava/lang/ClassLoader;"),
        ("loader", "()Ldalvik/system/DexClassLoader;"),
        ("classLoader", "()Ljava/lang/ClassLoader;"),
    ];
    let guard = sources.into_iter().find_map(|(name, sig)| {
        let mut source = env
            .call_static_method(&init_class, name, sig, &[])
            .ok()
            .and_then(|value| value.l().ok())
            .filter(|object| !object.is_null());
        // 失败的取法会挂起异常，先清掉再写日志：`record` 自己也要走 JNI。
        let _ = env.exception_clear();
        if cfg!(debug_assertions) {
            let shown = source.as_ref().map_or_else(
                || "null".to_owned(),
                |object| text_of(env, object).unwrap_or_else(|_| "?".to_owned()),
            );
            record(env, context, &format!("Init.{name}() = {shown}"));
        }
        source.take()
    });
    let classes = match guard {
        Some(guard) => env
            .new_global_ref(&guard)
            .map_err(|error| format!("Java 插件类加载器引用创建失败：{error}"))?,
        None => global(env, loader)?,
    };
    let init_ref = env
        .new_global_ref(&init_class)
        .map_err(|error| format!("Java 插件 Init 引用创建失败：{error}"))?;
    Ok((classes, Some(init_ref)))
}

/// 给同一个对象再建一个全局引用（`GlobalRef` 不能 clone，`Arc` 之外需要独立持有时用它）。
fn global<'local>(env: &mut JNIEnv<'local>, object: &GlobalRef) -> Result<GlobalRef, String> {
    env.new_global_ref(object.as_obj())
        .map_err(|error| format!("Java 引用创建失败：{error}"))
}

/// 把 JAR 写进 cache 并设为只读：targetSdk 34+ 要求动态加载的 dex 文件不可写。
fn store_jar(
    env: &mut JNIEnv<'_>,
    context: &GlobalRef,
    jar: &[u8],
    key: &str,
) -> Result<String, String> {
    let dir = PathBuf::from(cache_dir(env, context)?).join("pholix-jar");
    std::fs::create_dir_all(&dir).map_err(|error| format!("JAR 缓存目录创建失败：{error}"))?;
    let path = dir.join(format!("{key}.jar"));
    // 只按长度判断复用：内容哈希相同、写坏过的话长度也对不上，会覆盖重写。
    let complete = path
        .metadata()
        .is_ok_and(|meta| meta.len() == jar.len() as u64);
    if !complete {
        crate::spider::write_atomic(&path, jar)
            .map_err(|error| format!("JAR 缓存写入失败：{error}"))?;
        let head = jar.get(..4).unwrap_or(jar);
        record(
            env,
            context,
            &format!("store {key}.jar {} bytes head {head:02x?}", jar.len()),
        );
    }
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| "JAR 缓存路径不是 UTF-8".to_owned())
}

fn cache_dir(env: &mut JNIEnv<'_>, context: &GlobalRef) -> Result<String, String> {
    // `getCacheDir` 是加固壳自己写 `.so` 与解密 dex 的目录，jar 也放在这里。
    let dir = match env.call_method(context, "getCacheDir", "()Ljava/io/File;", &[]) {
        Ok(dir) => dir.l().map_err(jni_error)?,
        Err(_) => {
            // 挂起的异常必须先清掉，否则 `getFilesDir` 那次调用会带着异常执行。
            let _ = env.exception_clear();
            env.call_method(context, "getFilesDir", "()Ljava/io/File;", &[])
                .map_err(jni_error)?
                .l()
                .map_err(jni_error)?
        }
    };
    let path = env
        .call_method(&dir, "getAbsolutePath", "()Ljava/lang/String;", &[])
        .map_err(jni_error)?
        .l()
        .map_err(jni_error)?;
    text_of(env, &path)
}

/// `Context.getCodeCacheDir()`：加固壳的 `sharedb/config.jar` 就落在这里。
fn code_cache_dir(env: &mut JNIEnv<'_>, context: &GlobalRef) -> Result<String, String> {
    let dir = env
        .call_method(context, "getCodeCacheDir", "()Ljava/io/File;", &[])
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

/// 探针：壳的原生解密依赖 `Init.classLoader()` 上的 `assets/*`；把「它到底能看到什么」写进日志。
///
/// 只看结果不看猜测：这个 classLoader 是不是 JAR 的加载器、加密载荷与 `.so` 能否从它解析出来。
fn probe_shell(env: &mut JNIEnv<'_>, context: &GlobalRef, init: &GlobalRef) {
    let class_loader = reflect_class_loader(env, init);
    let _ = env.exception_clear();
    let shown = match class_loader.as_ref() {
        None => "null".to_owned(),
        Some(loader) => {
            let text = call_to_string(env, loader);
            text_of(env, &text).unwrap_or_else(|_| "?".to_owned())
        }
    };
    record(env, context, &format!("壳 Init.classLoader() = {shown}"));
    let Some(loader) = class_loader else {
        return;
    };
    let so = resource_url(env, &loader, "assets/ftyguard_v8.so");
    let payload = resource_url(env, &loader, "assets/ftyshinidie.guard");
    record(
        env,
        context,
        &format!("壳资源 guard.so = {so}，载荷 guard = {payload}"),
    );
}

/// 反射调 `Init.classLoader()`：静态方法用 `Method.invoke(null, …)`，不必把 `GlobalRef` 转 `JClass`。
fn reflect_class_loader<'local>(
    env: &mut JNIEnv<'local>,
    init: &GlobalRef,
) -> Option<JObject<'local>> {
    let name = jstring(env, "classLoader").ok()?;
    let types = env
        .new_object_array(0, "java/lang/Class", JObject::null())
        .ok()?;
    let method = env
        .call_method(
            init,
            "getMethod",
            "(Ljava/lang/String;[Ljava/lang/Class;)Ljava/lang/reflect/Method;",
            &[JValue::Object(&name), JValue::Object(&types)],
        )
        .and_then(|value| value.l())
        .ok()?;
    let receiver = JObject::null();
    let arguments = env
        .new_object_array(0, "java/lang/Object", JObject::null())
        .ok()?;
    env.call_method(
        &method,
        "invoke",
        "(Ljava/lang/Object;[Ljava/lang/Object;)Ljava/lang/Object;",
        &[JValue::Object(&receiver), JValue::Object(&arguments)],
    )
    .and_then(|value| value.l())
    .ok()
    .filter(|object| !object.is_null())
}

/// `obj.toString()`；失败返回 null 对象（调用方按需展示）。
fn call_to_string<'local>(env: &mut JNIEnv<'local>, obj: &JObject<'local>) -> JObject<'local> {
    env.call_method(obj, "toString", "()Ljava/lang/String;", &[])
        .and_then(|value| value.l())
        .unwrap_or_else(|_| {
            let _ = env.exception_clear();
            JObject::null()
        })
}

/// `loader.getResource(name)` 的字符串形式；找不到就是 `null`。
fn resource_url(env: &mut JNIEnv<'_>, loader: &JObject<'_>, name: &str) -> String {
    let Ok(path) = jstring(env, name) else {
        return "?".to_owned();
    };
    let url = env
        .call_method(
            loader,
            "getResource",
            "(Ljava/lang/String;)Ljava/net/URL;",
            &[JValue::Object(&path)],
        )
        .and_then(|value| value.l())
        .ok();
    let _ = env.exception_clear();
    match url {
        None => "null".to_owned(),
        Some(url) => {
            let text = call_to_string(env, &url);
            text_of(env, &text).unwrap_or_else(|_| "?".to_owned())
        }
    }
}

/// 把加固壳解密出的 `config.jar` 复制到外部数据目录：debug 构建里能把载荷 dex 拿出来
/// 静态列出它引用的全部宿主类，不用靠崩溃日志一个个试。
fn export_decrypted(env: &mut JNIEnv<'_>, context: &GlobalRef) {
    let Ok(cache) = code_cache_dir(env, context) else {
        return;
    };
    let source = PathBuf::from(&cache).join("sharedb").join("config.jar");
    // 壳没产出解密 dex 时 `Init.loader()` 依然返回带该路径的加载器，`getSpider` 于是恒为 null：
    // 这一行把「路径在、文件不在」区分出来，省得猜。
    let describe = |path: &PathBuf| {
        path.metadata().map_or_else(
            |error| format!("缺失（{error}）"),
            |meta| format!("{} 字节", meta.len()),
        )
    };
    let cached = PathBuf::from(cache_dir(env, context).unwrap_or_default())
        .join("sharedb")
        .join("config.jar");
    record(
        env,
        context,
        &format!(
            "壳解密产物 codeCache={}，cache={}",
            describe(&source),
            describe(&cached)
        ),
    );
    if !source.exists() {
        return;
    }
    let Some(target) = external_dir(env, context) else {
        return;
    };
    match std::fs::copy(&source, target.join("decrypted-config.jar")) {
        Ok(bytes) => record(env, context, &format!("导出解密 dex：{bytes} 字节")),
        Err(error) => record(env, context, &format!("导出解密 dex 失败：{error}")),
    }
}

/// 把一次加载失败追加到外部数据目录的 `pholix-jar.log`（只 debug 构建）。
///
/// 为什么：ART 抛出的 Java 异常被我们 catch 后转成 `Err`，logcat 里看不到栈；
/// 真机排障需要一个不用 root、`adb shell cat /sdcard/Android/data/<pkg>/files/…` 就能拿到的地方。
fn record(env: &mut JNIEnv<'_>, context: &GlobalRef, message: &str) {
    if !cfg!(debug_assertions) {
        return;
    }
    let Some(directory) = external_dir(env, context) else {
        return;
    };
    let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(directory.join("pholix-jar.log"))
    else {
        return;
    };
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let _ = std::io::Write::write_all(&mut file, format!("{seconds} {message}\n").as_bytes());
}

/// `Context.getExternalFilesDir(null)` 的绝对路径；拿不到就不记日志，不影响加载。
fn external_dir(env: &mut JNIEnv<'_>, context: &GlobalRef) -> Option<PathBuf> {
    let null = JObject::null();
    let dir = env
        .call_method(
            context,
            "getExternalFilesDir",
            "(Ljava/lang/String;)Ljava/io/File;",
            &[JValue::Object(&null)],
        )
        .ok()?
        .l()
        .ok()?;
    let path = env
        .call_method(&dir, "getAbsolutePath", "()Ljava/lang/String;", &[])
        .ok()?
        .l()
        .ok()?;
    let text = text_of(env, &path).ok()?;
    Some(PathBuf::from(text))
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
