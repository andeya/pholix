//! Android 上的 Jar 爬虫宿主：通过 JNI 把 CatVod `Spider` 交给系统运行时（ART）。
//!
//! 这是 TVBox 生态的原始合同：`DexClassLoader` 加载 JAR → 调用 jar 自带的
//! `com.github.catvod.spider.Init.init(Context)` → `loadClass` + 无参构造 → `init(Context, ext)`，
//! 之后按 `Spider` 合同反射调用。加固 JAR 的壳 dex 会在 `Init.init` 里释放并加载
//! 自己的 `.so`、把真实 dex 解密到 `code_cache/sharedb/config.jar`、用它建好加载器后**立刻删掉
//! 这个文件**（ART 已把 dex 读进内存，之后照样能出类）——产物不在磁盘上不是故障。
//!
//! 站点类 `XxxGuard` 只是壳里的桩：构造时向壳要真实实例，所有调用原样转发。
//! 真实实例以及它们 `super.init(Context)`、`client()`、`safeDns()` 所依赖的父类行为，
//! 都由宿主 API dex（`api/catvod-api.dex`，见其 README）提供。
//!
//! `JavaVM` 与 `Application` 上下文由根包在启动时用 [`install_runtime`] 注入。

use std::collections::HashMap;
use std::io::Read;

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, LazyLock, Mutex};

use jni::objects::{GlobalRef, JObject, JObjectArray, JString, JValue, JValueOwned};
use jni::{JNIEnv, JavaVM};
use sha2::{Digest, Sha256};

use crate::spider::{Arg, Job, ProxyReply};

/// 根包注入的进程级运行时。
struct Runtime {
    vm: JavaVM,
    context: GlobalRef,
}

static RUNTIME: LazyLock<Mutex<Option<Arc<Runtime>>>> = LazyLock::new(|| Mutex::new(None));

/// 宿主 API（`com.github.catvod.crawler.Spider` 等）所在的加载器，进程内取一次。
///
/// CatVod 系客户端由 APK 提供这些类并作为 JAR `DexClassLoader` 的父加载器。构建时
/// `rune.toml` 的 `[rune-dist.android] dex` 把 `api/catvod-api.dex` 与 `api/host-deps.dex`
/// 注入 APK（`classes2/3.dex`），它们就在应用类加载器里——这是唯一可用的形态：真机实测
/// 只在内存里给 `Spider` 而应用类加载器里没有它时，加固壳的 `Init.loader()` 连自己的类都
/// 找不到，所有 Guard 站点 NPE。所以缺了注入直接报错，不做会掩盖问题的回落。
static API_LOADER: LazyLock<Mutex<Option<GlobalRef>>> = LazyLock::new(|| Mutex::new(None));

/// 取应用类加载器；它里面必须已有 `com.github.catvod.crawler.Spider`（见 [`API_LOADER`]）。
fn api_loader(env: &mut JNIEnv<'_>, runtime: &Runtime) -> Result<GlobalRef, String> {
    let mut slot = API_LOADER
        .lock()
        .map_err(|_| "宿主 API 加载器表已损坏".to_owned())?;
    if let Some(loader) = slot.as_ref() {
        return Ok(loader.clone());
    }
    let app_loader = env
        .call_method(
            &runtime.context,
            "getClassLoader",
            "()Ljava/lang/ClassLoader;",
            &[],
        )
        .map_err(jni_error)?
        .l()
        .map_err(jni_error)?;
    let spider = jstring(env, "com.github.catvod.crawler.Spider")?;
    env.call_method(
        &app_loader,
        "loadClass",
        "(Ljava/lang/String;)Ljava/lang/Class;",
        &[JValue::Object(&spider)],
    )
    .map_err(|_| {
        let _ = env.exception_clear();
        "应用类加载器里没有 com.github.catvod.crawler.Spider：APK 缺少注入的 catvod-api.dex，         检查 rune.toml 的 [rune-dist.android] dex"
            .to_owned()
    })?;
    let loader = env
        .new_global_ref(&app_loader)
        .map_err(|error| format!("应用类加载器引用创建失败：{error}"))?;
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
/// `classes` 是真正出站点类的那个——加固壳在 `Init.init` 里经原生代码解密出 dex 并建好加载器，
/// 经 `Init.loader()` 暴露出来。普通 JAR 没有这一层，两者是同一个加载器。
struct JarLoader {
    jar: GlobalRef,
    classes: GlobalRef,
    /// jar 自带的 `Init` 类（加固壳）；有它才能走 `Init.getSpider(name)` 这条入口。
    init: Option<GlobalRef>,
}

/// 站点 `proxy(Map)` 返回的 `InputStream`：持有全局引用和 `JavaVM`，
/// 代理服务的连接线程按需 `attach_current_thread` 后分块读取，drop 即释放引用。
pub struct ProxyStream {
    stream: GlobalRef,
    vm: JavaVM,
}

impl ProxyStream {
    pub(crate) fn new(env: &mut JNIEnv<'_>, stream: JObject<'_>) -> Result<Self, String> {
        let stream = env
            .new_global_ref(&stream)
            .map_err(|error| format!("代理流引用创建失败：{error}"))?;
        let vm = env.get_java_vm().map_err(jni_error)?;
        Ok(Self { stream, vm })
    }
}

impl Read for ProxyStream {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let mut env = self.vm.attach_current_thread().map_err(|error| {
            std::io::Error::other(format!("代理读取线程附加 JVM 失败：{error}"))
        })?;
        let length =
            i32::try_from(buffer.len()).map_err(|_| std::io::Error::other("代理读取缓冲区过大"))?;
        let array = env
            .new_byte_array(length)
            .map_err(|error| std::io::Error::other(format!("代理读取缓冲区创建失败：{error}")))?;
        let read = env
            .call_method(&self.stream, "read", "([B)I", &[JValue::Object(&array)])
            .map_err(|error| {
                std::io::Error::other(exception_or_jni(&mut env, error, "代理流读取失败"))
            })?
            .i()
            .map_err(|error| std::io::Error::other(format!("代理流读取返回值异常：{error}")))?;
        if read <= 0 {
            return Ok(0);
        }
        let read =
            usize::try_from(read).map_err(|_| std::io::Error::other("代理流读取长度异常"))?;
        // JNI 的 `jbyte` 是有符号的，先按 `i8` 读出再逐字节转回。
        let mut bytes = vec![0i8; read];
        env.get_byte_array_region(&array, 0, &mut bytes)
            .map_err(|error| std::io::Error::other(format!("代理流读取数据失败：{error}")))?;
        buffer[..read].copy_from_slice(&bytes.iter().map(|byte| *byte as u8).collect::<Vec<_>>());
        Ok(read)
    }
}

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
        if let Job::Proxy { params, reply } = job {
            let framed: Result<Result<ProxyReply, String>, jni::errors::Error> =
                env.with_local_frame(32, |env| Ok(call_proxy(env, &instance, &params)));
            let result = framed.unwrap_or_else(|error| Err(format!("JNI 调用失败：{error}")));
            let _ = reply.send(result);
            continue;
        }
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
///
/// 加载器按 JAR 内容在进程内共用；一个站点起不来是它自己的事（类缺失或构造抛异常），
/// 不重建加载器、不重跑 `Init.init`：那会把一个站点的失败放大成同一 JAR 下所有站点的失败。
fn start(
    env: &mut JNIEnv<'_>,
    runtime: &Runtime,
    jar: &[u8],
    class: &str,
    init: Option<&str>,
) -> Result<GlobalRef, String> {
    let handle = loader(env, runtime, jar)?;
    spawn(env, runtime, &handle, class, init)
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
    // 壳的 `Init.getSpider` 在每个新附加的线程上第一次调用一定返回 null（真机实测：不预热时
    // 所有 Guard 桩都拿不到真实实例，`init` 一调就 NPE），而桩的构造器正是靠它拿实例。
    // 先用一个不存在的名字把它叫醒，再构造桩。
    if let Some(frame_init) = loader.init.as_ref() {
        let _ = call_shell_get_spider(env, frame_init, SHELL_WARMUP_CLASS);
    }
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

/// 用 JAR 自己的 `DexClassLoader` 加载站点类并构造实例；那里找不到才用壳的解密加载器。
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

/// 预热用的类名：壳里不可能有它，`Init.getSpider` 对它只会返回 null。
const SHELL_WARMUP_CLASS: &str = "__pholix_warmup__";

/// 调一次加固壳的静态 `Init.getSpider(name)`：返回 null 或抛异常都算 `None`（异常已清掉）。
///
/// 用反射取方法而不是 JNI 签名：壳 `getSpider` 的返回类型是 CatVod 的 `Spider`，
/// 我们不需要把那个类加载起来才能调用它。
fn call_shell_get_spider<'local>(
    env: &mut JNIEnv<'local>,
    init: &JObject<'_>,
    name: &str,
) -> Option<JObject<'local>> {
    let context_class = env.find_class("java/lang/String").ok()?;
    let parameters = env
        .new_object_array(1, "java/lang/Class", &context_class)
        .ok()?;
    let method_name = jstring(env, "getSpider").ok()?;
    let method = env
        .call_method(
            init,
            "getMethod",
            "(Ljava/lang/String;[Ljava/lang/Class;)Ljava/lang/reflect/Method;",
            &[JValue::Object(&method_name), JValue::Object(&parameters)],
        )
        .and_then(|value| value.l());
    let method = match method {
        Ok(method) => method,
        Err(_) => {
            let _ = env.exception_clear();
            return None;
        }
    };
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
        Ok(object) if !object.is_null() => Some(object),
        _ => {
            let _ = env.exception_clear();
            None
        }
    }
}

/// 经加固壳自己的 `Init.getSpider(类名)` 取实例，先试简名再试全名；拿不到返回 `None`。
fn spider_from_init(
    env: &mut JNIEnv<'_>,
    context: &GlobalRef,
    init: &GlobalRef,
    class: &str,
) -> Option<GlobalRef> {
    let simple = class.rsplit('.').next().unwrap_or(class);
    for name in [simple, class] {
        match call_shell_get_spider(env, init, name) {
            Some(object) => {
                if let Ok(instance) = env.new_global_ref(&object) {
                    if cfg!(debug_assertions) {
                        record(env, context, &format!("getSpider({name}) 成功"));
                    }
                    return Some(instance);
                }
            }
            None => {
                if cfg!(debug_assertions) {
                    record(env, context, &format!("getSpider({name}) 返回 null"));
                }
            }
        }
    }
    None
}

/// 取 `Object[]` 的第 `index` 个元素；`None` 表示该位置是 `null`。
fn element<'local>(
    env: &mut JNIEnv<'local>,
    array: &JObjectArray<'_>,
    index: i32,
) -> Result<Option<JObject<'local>>, String> {
    let value: JObject<'local> = env
        .get_object_array_element(array, index)
        .map_err(jni_error)?;
    Ok((!value.is_null()).then_some(value))
}

/// 调站点的 `proxy(Map)`，把 `Object[]{status, mime, InputStream, headers?}` 拆成 [`ProxyReply`]。
fn call_proxy(
    env: &mut JNIEnv<'_>,
    instance: &GlobalRef,
    params: &std::collections::BTreeMap<String, String>,
) -> Result<ProxyReply, String> {
    let args = Args::new(env, &[Arg::Map(params.clone())])?;
    let result = env
        .call_method(
            instance,
            "proxy",
            "(Ljava/util/Map;)[Ljava/lang/Object;",
            &args.values(),
        )
        .map_err(|error| exception_or_jni(env, error, "站点 proxy 调用失败"))?
        .l()
        .map_err(jni_error)?;
    let array = JObjectArray::from(result);
    let length = env.get_array_length(&array).map_err(jni_error)?;
    if length < 3 {
        return Err("站点 proxy 返回的数组长度不足".to_owned());
    }
    let array = &array;
    let status = match element(env, array, 0)? {
        Some(value) => env
            .call_method(&value, "intValue", "()I", &[])
            .map_err(jni_error)?
            .i()
            .map_err(|error| format!("站点 proxy 状态码读取失败：{error}"))?,
        None => 500,
    };
    let mime = match element(env, array, 1)? {
        Some(value) => text_of(env, &value)?,
        None => String::new(),
    };
    let headers = match element(env, array, 3)? {
        Some(value) => Some(java_string_map(env, &value)?),
        None => None,
    };
    let stream = match element(env, array, 2)? {
        Some(value) => Some(ProxyStream::new(env, value)?),
        None => None,
    };
    Ok(ProxyReply {
        status,
        mime,
        headers,
        stream,
    })
}

/// 把 Java `Map<String,String>` 读成 Rust 的表；站点的 `proxy` 用它回响应头。
fn java_string_map(
    env: &mut JNIEnv<'_>,
    map: &JObject<'_>,
) -> Result<std::collections::BTreeMap<String, String>, String> {
    let entry_set = env
        .call_method(map, "entrySet", "()Ljava/util/Set;", &[])
        .map_err(jni_error)?
        .l()
        .map_err(jni_error)?;
    let iterator = env
        .call_method(&entry_set, "iterator", "()Ljava/util/Iterator;", &[])
        .map_err(jni_error)?
        .l()
        .map_err(jni_error)?;
    let mut out = std::collections::BTreeMap::new();
    loop {
        let has_next = env
            .call_method(&iterator, "hasNext", "()Z", &[])
            .map_err(jni_error)?
            .z()
            .map_err(jni_error)?;
        if !has_next {
            break;
        }
        let entry = env
            .call_method(&iterator, "next", "()Ljava/lang/Object;", &[])
            .map_err(jni_error)?
            .l()
            .map_err(jni_error)?;
        let key = env
            .call_method(&entry, "getKey", "()Ljava/lang/Object;", &[])
            .map_err(jni_error)?
            .l()
            .map_err(jni_error)?;
        let value = env
            .call_method(&entry, "getValue", "()Ljava/lang/Object;", &[])
            .map_err(jni_error)?
            .l()
            .map_err(jni_error)?;
        out.insert(text_of(env, &key)?, text_of(env, &value)?);
    }
    Ok(out)
}

/// 调插件的 `init(Context, extend)`。
///
/// 这是 CatVod `Spider` 上唯一的 init 入口：宿主基类把它转给 `init(Context)`，插件按需覆盖其一。
/// 抛出的任何异常都原样上报——包括 `NoSuchMethodError`，它说明宿主 API 缺了插件要调的方法，
/// 不是「这个插件不需要 init」。
fn init_instance(
    env: &mut JNIEnv<'_>,
    context: &GlobalRef,
    instance: &GlobalRef,
    extend: &str,
) -> Result<(), String> {
    let extend = jstring(env, extend)?;
    env.call_method(
        instance,
        "init",
        "(Landroid/content/Context;Ljava/lang/String;)V",
        &[JValue::Object(context.as_obj()), JValue::Object(&extend)],
    )
    .map(|_| ())
    .map_err(|error| exception_or_jni(env, error, "Java 插件 init 失败"))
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
    capture_shell_artifact(env, context);
    ensure_databases_dir(env, context)?;
    invoke_shell_init(env, context, &init)?;
    // 壳解密出的 dex 由它自己的加载器出类，访问器各版本不同：CatVod 用 `getLoader`，
    // fty 系加固用 `loader`（`DexClassLoader`）/`classLoader`；都没有就还是我们建的那个。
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

/// 壳的 `Init.init` 会读 `<data>/databases/tv` 里的 `Config` 表（`SELECT … FROM Config WHERE type = …`），
/// 这是 TVBox 系 App 用 Room 建的库；表结构与 TV 项目导出的 Room schema 一致。
const TV_CONFIG_SCHEMA: [&str; 2] = [
    "CREATE TABLE IF NOT EXISTS `Config` (`id` INTEGER PRIMARY KEY AUTOINCREMENT NOT NULL, \
     `type` INTEGER NOT NULL, `time` INTEGER NOT NULL, `url` TEXT, `json` TEXT, `name` TEXT, \
     `logo` TEXT, `home` TEXT, `parse` TEXT)",
    "CREATE UNIQUE INDEX IF NOT EXISTS `index_Config_url_type` ON `Config` (`url`, `type`)",
];

/// 建好壳要用的 `<data>/databases/tv`：库文件、`Config` 表都在，壳才能完成初始化。
///
/// 壳用不带 `CREATE_IF_NECESSARY` 的 `SQLiteDatabase.openDatabase` 打开它，文件要先在；
/// 用 `openOrCreateDatabase`：真机实测 `openDatabase` 带 `CREATE_IF_NECESSARY` 在文件不存在时
/// 同样报 `doesn't exist`。建表语句都是 `IF NOT EXISTS`，已有库不受影响。
fn ensure_databases_dir(env: &mut JNIEnv<'_>, context: &GlobalRef) -> Result<(), String> {
    let files = env
        .call_method(context, "getFilesDir", "()Ljava/io/File;", &[])
        .map_err(jni_error)?
        .l()
        .map_err(jni_error)?;
    let parent = env
        .call_method(&files, "getParentFile", "()Ljava/io/File;", &[])
        .map_err(jni_error)?
        .l()
        .map_err(jni_error)?;
    let name = jstring(env, "databases")?;
    let dir = env
        .new_object(
            "java/io/File",
            "(Ljava/io/File;Ljava/lang/String;)V",
            &[JValue::Object(&parent), JValue::Object(&name)],
        )
        .map_err(|error| exception_or_jni(env, error, "建 databases 目录失败"))?;
    let exists = env
        .call_method(&dir, "exists", "()Z", &[])
        .map_err(jni_error)?
        .z()
        .map_err(jni_error)?;
    if !exists {
        let created = env
            .call_method(&dir, "mkdirs", "()Z", &[])
            .map_err(jni_error)?
            .z()
            .map_err(jni_error)?;
        if !created {
            return Err("建 databases 目录失败".to_owned());
        }
    }
    let db_name = jstring(env, "tv")?;
    let db = env
        .new_object(
            "java/io/File",
            "(Ljava/io/File;Ljava/lang/String;)V",
            &[JValue::Object(&dir), JValue::Object(&db_name)],
        )
        .map_err(|error| exception_or_jni(env, error, "建 tv 库文件失败"))?;
    let db_path = env
        .call_method(&db, "getAbsolutePath", "()Ljava/lang/String;", &[])
        .map_err(jni_error)?
        .l()
        .map_err(jni_error)?;
    let opened = env
        .call_static_method(
            "android/database/sqlite/SQLiteDatabase",
            "openOrCreateDatabase",
            "(Ljava/lang/String;Landroid/database/sqlite/SQLiteDatabase$CursorFactory;)Landroid/database/sqlite/SQLiteDatabase;",
            &[JValue::Object(&db_path), JValue::Object(&JObject::null())],
        )
        .map_err(|error| exception_or_jni(env, error, "建 tv 库文件失败"))?;
    let opened = opened.l().map_err(jni_error)?;
    for statement in TV_CONFIG_SCHEMA {
        let statement = jstring(env, statement)?;
        env.call_method(
            &opened,
            "execSQL",
            "(Ljava/lang/String;)V",
            &[JValue::Object(&statement)],
        )
        .map_err(|error| exception_or_jni(env, error, "建 Config 表失败"))?;
    }
    env.call_method(&opened, "close", "()V", &[])
        .map_err(jni_error)?;
    Ok(())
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

/// debug：壳把解密产物写出、建好加载器后立刻删掉文件（只留内存映射），事后拿不到载荷。
/// 这里起一个线程盯住 `code_cache/sharedb/config.jar`，一出现就整份读走，拷到外部数据目录的
/// `decrypted-config.jar`，用来静态核对载荷引用了哪些宿主类（见 `api/README.md`）；最多盯 20 秒。
fn capture_shell_artifact(env: &mut JNIEnv<'_>, context: &GlobalRef) {
    if !cfg!(debug_assertions) {
        return;
    }
    let (Ok(code), Ok(jar_dir), Some(target)) = (
        code_cache_dir(env, context),
        cache_dir(env, context),
        external_dir(env, context),
    ) else {
        return;
    };
    let _ = env.exception_clear();
    let source = PathBuf::from(&code).join("sharedb").join("config.jar");
    let spawned = std::thread::Builder::new()
        .name("shell-capture".to_owned())
        .spawn(move || {
            // 壳自己的原始 jar 也导出一份：核对 Guard 桩与壳 Init 的字节码时不用再猜。
            if let Ok(entries) = std::fs::read_dir(PathBuf::from(&jar_dir).join("pholix-jar"))
                && let Some(entry) = entries
                    .flatten()
                    .find(|entry| entry.path().extension().is_some_and(|ext| ext == "jar"))
                && let Ok(bytes) = std::fs::read(entry.path())
                && let Err(error) = std::fs::write(target.join("shell-original.jar"), &bytes)
            {
                eprintln!("shell-capture: 导出壳 jar 失败：{error}");
            }
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            let mut best: Option<Vec<u8>> = None;
            while std::time::Instant::now() < deadline {
                match std::fs::read(&source) {
                    // 写到一半也会被读到，所以只保留最完整（最长）的那一份。
                    Ok(bytes) if bytes.len() > best.as_ref().map_or(0, Vec::len) => {
                        best = Some(bytes);
                    }
                    Ok(_) => {}
                    Err(_) if best.is_some() => break,
                    Err(_) => {}
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            if let Some(bytes) = best
                && let Err(error) = std::fs::write(target.join("decrypted-config.jar"), &bytes)
            {
                eprintln!("shell-capture: 导出载荷失败：{error}");
            }
        });
    if let Err(error) = spawned {
        record(env, context, &format!("载荷捕获线程启动失败：{error}"));
    }
}

/// 取出并清掉当前挂起的 Java 异常，解包成真正要报告的那个异常对象。
fn pending_throwable<'local>(env: &mut JNIEnv<'local>) -> Option<JObject<'local>> {
    let throwable = env.exception_occurred().ok()?;
    if throwable.is_null() {
        return None;
    }
    let _ = env.exception_clear();
    let throwable: JObject = throwable.into();
    Some(invocation_cause(env, &throwable).unwrap_or(throwable))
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
    let throwable = pending_throwable(env)?;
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

    /// `Config` 表结构必须与 TV 项目 Room 导出的一致：壳按它的列名查、改这张表。
    #[test]
    fn tv_config_schema_matches_room_export() {
        let create = TV_CONFIG_SCHEMA[0].replace(' ', "");
        for column in [
            "`id`INTEGERPRIMARYKEYAUTOINCREMENTNOTNULL",
            "`type`INTEGERNOTNULL",
            "`time`INTEGERNOTNULL",
            "`url`TEXT",
            "`json`TEXT",
            "`name`TEXT",
            "`logo`TEXT",
            "`home`TEXT",
            "`parse`TEXT",
        ] {
            assert!(create.contains(column), "Config 表缺列：{column}");
        }
        assert!(
            TV_CONFIG_SCHEMA[1].contains("UNIQUE INDEX IF NOT EXISTS"),
            "Config 要有 (url, type) 唯一索引"
        );
        assert!(
            TV_CONFIG_SCHEMA
                .iter()
                .all(|sql| sql.contains("IF NOT EXISTS")),
            "建表不能破坏已有库"
        );
    }
}
