//! 进程内 DEX 宿主：用 `dexvm` 执行 CatVod `Spider` 插件。
//!
//! `dexvm::Context` 不是 `Send`，因此与 `pholix-py` 一样由独立工作线程持有解释器，
//! 主线程只投递调用；[`JarSpider`] 是线程安全句柄，实现 [`pholix_spider::Spider`]。

use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

use dexvm::vm::Vm;
use dexvm::vm::object::Native;
use dexvm::vm::value::JValue;
use dexvm::{Context, SandboxOptions};
use pholix_spider::{Spider, SpiderError};

use crate::host;

/// JAR 插件的类包名：`csp_Demo` → `com.github.catvod.spider.Demo`。
const SPIDER_PACKAGE: &str = "com.github.catvod.spider.";
const CONTEXT_CLASS: &str = "Landroid/content/Context;";
const ARRAY_LIST_CLASS: &str = "Ljava/util/ArrayList;";
const HASH_MAP_CLASS: &str = "Ljava/util/HashMap;";

/// [`JarSpider`] 启动参数。
#[derive(Debug, Clone, Default)]
pub struct JarSpiderOptions {
    /// 站点 `api`（`csp_类名`），用于推断插件类名与诊断。
    pub api: String,
    /// 显式指定插件类全名（点号）；`None` 时按 `api` 推断。
    pub class: Option<String>,
    /// `init` 的 `extend` 原文；`None` 表示不调用 `init`。
    pub init: Option<String>,
}

enum Arg {
    Str(String),
    Bool(bool),
    List(Vec<String>),
    Map(BTreeMap<String, String>),
}

enum Job {
    Call {
        name: &'static str,
        sig: &'static str,
        args: Vec<Arg>,
        fallback: &'static str,
        reply: Sender<Result<String, String>>,
    },
    Stop,
}

/// Java 爬虫：句柄线程安全，DEX 运行时留在工作线程内。
pub struct JarSpider {
    sender: Sender<Job>,
    worker: Option<JoinHandle<()>>,
    class: String,
    api: String,
}

impl JarSpider {
    /// 加载 JAR（zip 内 `classes*.dex` 或裸 DEX）并调用 `init`。
    ///
    /// # Errors
    /// 类名无法确定、线程创建失败、DEX 解析失败或插件 `init` 抛异常。
    pub fn spawn(jar: &[u8], options: JarSpiderOptions) -> Result<Self, SpiderError> {
        let class = resolve_class(options.class.as_deref(), &options.api)?;
        let (sender, jobs) = mpsc::channel();
        let (ready, started) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("pholix-jar".to_owned())
            .stack_size(4 * 1024 * 1024)
            .spawn({
                let jar = jar.to_vec();
                let class = class.clone();
                let init = options.init.clone();
                move || run(&jar, &class, init, jobs, ready)
            })
            .map_err(|error| SpiderError::new(format!("Java 工作线程启动失败：{error}")))?;
        match started.recv() {
            Ok(Ok(())) => Ok(Self {
                sender,
                worker: Some(worker),
                class,
                api: options.api,
            }),
            Ok(Err(message)) => {
                let _ = worker.join();
                Err(SpiderError::new(message))
            }
            Err(_) => {
                let _ = worker.join();
                Err(SpiderError::new("Java 工作线程未就绪"))
            }
        }
    }

    /// 站点 `api`，只用于诊断。
    #[must_use]
    pub fn api(&self) -> &str {
        &self.api
    }

    /// 实际加载的插件类（点号全名）。
    #[must_use]
    pub fn class(&self) -> &str {
        &self.class
    }

    fn call(
        &self,
        name: &'static str,
        sig: &'static str,
        args: Vec<Arg>,
        fallback: &'static str,
    ) -> Result<String, SpiderError> {
        let (reply, answer) = mpsc::channel();
        self.sender
            .send(Job::Call {
                name,
                sig,
                args,
                fallback,
                reply,
            })
            .map_err(|_| SpiderError::new("Java 工作线程已退出"))?;
        answer
            .recv()
            .map_err(|_| SpiderError::new("Java 工作线程未返回结果"))?
            .map_err(SpiderError::new)
    }
}

impl std::fmt::Debug for JarSpider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JarSpider")
            .field("api", &self.api)
            .field("class", &self.class)
            .finish()
    }
}

impl Drop for JarSpider {
    fn drop(&mut self) {
        let _ = self.sender.send(Job::Stop);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn resolve_class(explicit: Option<&str>, api: &str) -> Result<String, SpiderError> {
    if let Some(class) = explicit.map(str::trim).filter(|class| !class.is_empty()) {
        return Ok(class.to_owned());
    }
    let short = api
        .strip_prefix("csp_")
        .map(str::trim)
        .filter(|short| !short.is_empty())
        .ok_or_else(|| SpiderError::new(format!("无法从 api 推断 Java 插件类名：{api}")))?;
    Ok(format!("{SPIDER_PACKAGE}{short}"))
}

fn run(
    jar: &[u8],
    class: &str,
    init: Option<String>,
    jobs: Receiver<Job>,
    ready: mpsc::SyncSender<Result<(), String>>,
) {
    // dexvm 不解析 DEX 注解：先在宿主侧扫出 `@SerializedName` 与字段泛型签名，供 Gson 反射使用。
    host::set_class_annotations(crate::annotations::class_annotations(jar));
    let mut ctx = match Context::new_with(jar, SandboxOptions::default()) {
        Ok(ctx) => ctx,
        Err(error) => {
            let _ = ready.send(Err(format!("Java 插件 DEX 加载失败：{error}")));
            return;
        }
    };
    let tables = [
        host::HOST_NATIVES,
        host::GSON_ELEMENT_NATIVES,
        host::GSON_OBJECT_NATIVES,
        host::GSON_ARRAY_NATIVES,
        host::GSON_PRIMITIVE_NATIVES,
        host::GSON_OTHER_NATIVES,
        host::GSON_BUILDER_NATIVES,
        host::INTERFACE_STUBS,
        host::ANDROID_NATIVES,
        host::STRING_NATIVES,
        host::FUNCTIONAL_NATIVES,
        host::CATVOD_NET_NATIVES,
        crate::host_android::ANDROID_CONTEXT_NATIVES,
        crate::host_java::JAVA_NATIVES,
        crate::host_java::EXCEPTION_NATIVES,
    ];
    if let Err(error) = ctx.register_natives(&tables) {
        let _ = ready.send(Err(format!("Java 宿主原生表注册失败：{error}")));
        return;
    }
    if let Err(message) = link_host_classes(&mut ctx) {
        let _ = ready.send(Err(message));
        return;
    }
    // 兜底 stub 在显式宿主类链接之后登记：已声明的字段/方法不会被重复补位。
    if let Err(error) = crate::auto_stubs::register(ctx.vm()) {
        let _ = ready.send(Err(format!("Java 宿主兜底 stub 注册失败：{error}")));
        return;
    }
    let started = start_instance(&mut ctx, class, init.as_deref());
    let instance = match started {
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
        match job {
            Job::Call {
                name,
                sig,
                args,
                fallback,
                reply,
            } => {
                // dexvm 在空引用上会 panic；一次插件调用崩溃只回报错误，不让工作线程死掉。
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    call_method(&mut ctx, instance, name, sig, &args, fallback)
                }))
                .unwrap_or_else(|panic| {
                    Err(format!("Java 插件执行时崩溃：{}", panic_message(&panic)))
                });
                let _ = reply.send(result);
            }
            Job::Stop => break,
        }
    }
}

fn start_instance(ctx: &mut Context, class: &str, init: Option<&str>) -> Result<u32, String> {
    let descriptor = format!("L{};", class.replace('.', "/"));
    let class_id = ctx
        .vm()
        .ensure_class_by_desc(&descriptor)
        .map_err(|error| format!("Java 插件类加载失败（{class}）：{error}"))?;
    let instance = ctx
        .vm()
        .alloc_instance(class_id)
        .map_err(|error| format!("Java 插件实例创建失败：{error}"))?;
    if has_override(ctx.vm(), class_id, "<init>", "()V") {
        ctx.invoke_on(instance, "<init>", "()V", &[])
            .map_err(|error| format!("Java 插件构造失败：{}", describe_error(ctx, &error)))?;
    }
    let Some(extend) = init else {
        return Ok(instance);
    };
    if has_override(ctx.vm(), class_id, "init", "(Ljava/lang/String;)V") {
        let arg = ctx.vm().alloc_string(extend);
        ctx.invoke_on(instance, "init", "(Ljava/lang/String;)V", &[arg])
            .map_err(|error| format!("Java 插件 init 失败：{}", describe_error(ctx, &error)))?;
    } else if has_override(
        ctx.vm(),
        class_id,
        "init",
        "(Landroid/content/Context;Ljava/lang/String;)V",
    ) {
        let context_id = ctx
            .vm()
            .ensure_class_by_desc(CONTEXT_CLASS)
            .map_err(|error| format!("Android Context 占位类加载失败：{error}"))?;
        let context = ctx
            .vm()
            .alloc_instance(context_id)
            .map_err(|error| format!("Android Context 占位对象创建失败：{error}"))?;
        let arg = ctx.vm().alloc_string(extend);
        ctx.invoke_on(
            instance,
            "init",
            "(Landroid/content/Context;Ljava/lang/String;)V",
            &[JValue::Obj(context), arg],
        )
        .map_err(|error| format!("Java 插件 init 失败：{}", describe_error(ctx, &error)))?;
    } else if has_override(ctx.vm(), class_id, "init", "()V") {
        ctx.invoke_on(instance, "init", "()V", &[])
            .map_err(|error| format!("Java 插件 init 失败：{}", describe_error(ctx, &error)))?;
    }
    Ok(instance)
}

/// 插件类（或其 JAR 内父类）是否用字节码覆盖了该方法；只有宿主 shim 的默认实现不算。
fn has_override(vm: &Vm, class_id: u32, name: &str, sig: &str) -> bool {
    let mut current = Some(class_id);
    while let Some(id) = current {
        let Some(class) = vm.classes.get(id as usize) else {
            break;
        };
        if class.methods.iter().any(|method| {
            method.code.is_some() && vm.str_of(method.name) == name && vm.str_of(method.sig) == sig
        }) {
            return true;
        }
        current = class.superclass;
    }
    false
}

fn call_method(
    ctx: &mut Context,
    instance: u32,
    name: &str,
    sig: &str,
    args: &[Arg],
    fallback: &str,
) -> Result<String, String> {
    let class_id = ctx
        .vm()
        .object_class(JValue::Obj(instance))
        .ok_or_else(|| "Java 插件实例无效".to_owned())?;
    if !has_override(ctx.vm(), class_id, name, sig) {
        return Ok(fallback.to_owned());
    }
    let mut values = Vec::with_capacity(args.len());
    for arg in args {
        values.push(to_jvalue(ctx.vm(), arg).map_err(|error| error.to_string())?);
    }
    let result = ctx
        .invoke_on(instance, name, sig, &values)
        .map_err(|error| format!("{name} 调用失败：{}", describe_error(ctx, &error)))?;
    let text = ctx
        .vm()
        .str_of_jvalue(result)
        .unwrap_or_else(|| fallback.to_owned());
    ctx.gc();
    Ok(text)
}

/// dexvm 的宿主类默认只继承 `Object`；把 Gson 宿主类补成真实继承链
/// `JsonObject`/`JsonArray`/`JsonPrimitive` → `JsonElement` → `Object`（`JsonArray` 还实现
/// `Iterable`），否则 `checkcast JsonElement` 或 `(JsonObject) element` 会抛 `ClassCastException`。
/// 同时把 [`host::INTERFACE_STUBS`] 里的 stub 类标成 interface，让插件的 `implements` 解析通过。
fn link_host_classes(ctx: &mut Context) -> Result<(), String> {
    link_interface_stubs(ctx)?;
    let vm = ctx.vm();
    let element = vm
        .ensure_class_by_desc("Lcom/google/gson/JsonElement;")
        .map_err(|error| format!("Gson 宿主类加载失败：{error}"))?;
    let iterable = vm
        .ensure_class_by_desc("Ljava/lang/Iterable;")
        .map_err(|error| format!("Iterable 宿主类加载失败：{error}"))?;
    // 插件常把 `JsonObject`/`JsonArray` 当 `Map`/`List` 用（`checkcast`、`asMap`）。
    let map = vm
        .ensure_class_by_desc("Ljava/util/Map;")
        .map_err(|error| format!("Map 宿主接口加载失败：{error}"))?;
    let list = vm
        .ensure_class_by_desc("Ljava/util/List;")
        .map_err(|error| format!("List 宿主接口加载失败：{error}"))?;
    // dexvm 的 `LinkedHashMap`/`ArrayList` 原生方法按接收者类分派，JsonObject 作为接口挂在它们
    // 下面只为通过 `checkcast`；方法解析仍先命中 JsonObject 自己的实现。
    let linked_map = vm
        .ensure_class_by_desc("Ljava/util/LinkedHashMap;")
        .map_err(|error| format!("LinkedHashMap 宿主类加载失败：{error}"))?;
    for desc in [
        "Lcom/google/gson/JsonObject;",
        "Lcom/google/gson/JsonArray;",
        "Lcom/google/gson/JsonPrimitive;",
    ] {
        let class = vm
            .ensure_class_by_desc(desc)
            .map_err(|error| format!("Gson 宿主类加载失败：{error}"))?;
        let Some(entry) = vm.classes.get_mut(class as usize) else {
            return Err(format!("Gson 宿主类索引无效：{desc}"));
        };
        entry.superclass = Some(element);
        match desc {
            "Lcom/google/gson/JsonObject;" => {
                entry.interfaces.push(map);
                entry.interfaces.push(linked_map);
            }
            "Lcom/google/gson/JsonArray;" => {
                entry.interfaces.push(iterable);
                entry.interfaces.push(list);
            }
            _ => {}
        }
    }
    link_type_token(ctx)?;
    link_collections_fields(ctx)?;
    link_net_result_fields(ctx)?;
    link_util_fields(ctx)?;
    crate::host_android::link(ctx)?;
    crate::host_java::link(ctx)
}

/// Gson `TypeToken` 实例同时充当 `java.lang.reflect.Type`（`getType()` 直接返回自身），
/// 这样插件把它存进 `Type` 变量或做 `checkcast Type` 时都能通过。
fn link_type_token(ctx: &mut Context) -> Result<(), String> {
    let vm = ctx.vm();
    let reflect_type = vm
        .ensure_class_by_desc("Ljava/lang/reflect/Type;")
        .map_err(|error| format!("Type 宿主接口加载失败：{error}"))?;
    let type_token = vm
        .ensure_class_by_desc("Lcom/google/gson/reflect/TypeToken;")
        .map_err(|error| format!("TypeToken 宿主类加载失败：{error}"))?;
    let Some(entry) = vm.classes.get_mut(type_token as usize) else {
        return Err("TypeToken 宿主类索引无效".to_owned());
    };
    if !entry.interfaces.contains(&reflect_type) {
        entry.interfaces.push(reflect_type);
    }
    Ok(())
}

/// dexvm 的 `java.util.Collections` 只有 `emptyList()` 等方法、没有 `EMPTY_LIST` 等静态字段；
/// 真实插件会直接引用 `Collections.EMPTY_LIST`，这里补上三个空集合常量。
fn link_collections_fields(ctx: &mut Context) -> Result<(), String> {
    let vm = ctx.vm();
    let class_id = vm
        .ensure_class_by_desc("Ljava/util/Collections;")
        .map_err(|error| format!("Collections 宿主类加载失败：{error}"))?;
    let empty_list = vm
        .alloc_native("Ljava/util/ArrayList;", Native::List(Vec::new()))
        .map_err(|error| format!("Collections.EMPTY_LIST 分配失败：{error}"))?;
    let empty_set = vm
        .alloc_native("Ljava/util/HashSet;", Native::Set(Vec::new()))
        .map_err(|error| format!("Collections.EMPTY_SET 分配失败：{error}"))?;
    let empty_map = vm
        .alloc_native("Ljava/util/HashMap;", Native::Map(Vec::new()))
        .map_err(|error| format!("Collections.EMPTY_MAP 分配失败：{error}"))?;
    for (name, ty, value) in [
        ("EMPTY_LIST", "Ljava/util/List;", empty_list),
        ("EMPTY_SET", "Ljava/util/Set;", empty_set),
        ("EMPTY_MAP", "Ljava/util/Map;", empty_map),
    ] {
        let name_id = vm.intern(name);
        let ty_id = vm.intern(ty);
        let Some(class) = vm.classes.get_mut(class_id as usize) else {
            return Err("Collections 宿主类索引无效".to_owned());
        };
        let offset = class.statics.len() as u32;
        class.statics.push(value);
        class.statics_lazy.push(None);
        class
            .static_fields
            .insert((name_id, ty_id), (class_id, offset));
    }
    Ok(())
}

/// `Net$Result` 由宿主分配、插件直接读公开字段：给宿主类补上真实实例字段与偏移，
/// 让插件的 `result.code`/`result.headers`/`result.body`/`result.error` 走 `iget` 而不是找不到字段。
fn link_net_result_fields(ctx: &mut Context) -> Result<(), String> {
    let vm = ctx.vm();
    let class_id = vm
        .ensure_class_by_desc(host::NET_RESULT_CLASS)
        .map_err(|error| format!("Net$Result 宿主类加载失败：{error}"))?;
    let fields: Vec<(u32, u32)> = host::NET_RESULT_FIELDS
        .iter()
        .map(|(name, ty)| (vm.intern(name), vm.intern(ty)))
        .collect();
    let Some(class) = vm.classes.get_mut(class_id as usize) else {
        return Err("Net$Result 宿主类索引无效".to_owned());
    };
    for (offset, (name_id, ty_id)) in fields.into_iter().enumerate() {
        let offset = u32::try_from(offset).map_err(|_| "Net$Result 字段过多".to_owned())?;
        class
            .instance_fields
            .push((name_id, ty_id, dexvm::vm::class::ACC_PUBLIC));
        class.field_offsets.insert((name_id, ty_id), offset);
    }
    Ok(())
}

/// `com.github.catvod.utils.Util` 的静态字段（`OKHTTP`/`CHROME`/`URL_SAFE`）：dexvm 宿主类没有
/// 静态字段表，这里注入值并登记 `static_fields`，让插件的 `sget-object`/`sget` 能读到。
fn link_util_fields(ctx: &mut Context) -> Result<(), String> {
    let vm = ctx.vm();
    let class_id = vm
        .ensure_class_by_desc(host::UTIL_CLASS)
        .map_err(|error| format!("Util 宿主类加载失败：{error}"))?;
    let okhttp = vm.alloc_string(host::UTIL_OKHTTP);
    let chrome = vm.alloc_string(host::UTIL_CHROME);
    let fields = [
        ("OKHTTP", "Ljava/lang/String;", okhttp),
        ("CHROME", "Ljava/lang/String;", chrome),
        ("URL_SAFE", "I", JValue::Int(host::UTIL_URL_SAFE)),
    ];
    for (name, ty, value) in fields {
        let name_id = vm.intern(name);
        let ty_id = vm.intern(ty);
        let Some(class) = vm.classes.get_mut(class_id as usize) else {
            return Err("Util 宿主类索引无效".to_owned());
        };
        let offset = class.statics.len() as u32;
        class.statics.push(value);
        class.statics_lazy.push(None);
        class
            .static_fields
            .insert((name_id, ty_id), (class_id, offset));
    }
    Ok(())
}

fn link_interface_stubs(ctx: &mut Context) -> Result<(), String> {
    let vm = ctx.vm();
    for desc in host::STREAM_INTERFACES {
        let class = vm
            .ensure_class_by_desc(desc)
            .map_err(|error| format!("宿主接口加载失败（{desc}）：{error}"))?;
        if let Some(slot) = vm.classes.get_mut(class as usize) {
            slot.is_interface = true;
            slot.is_abstract = true;
            slot.access_flags |= dexvm::vm::class::ACC_INTERFACE | dexvm::vm::class::ACC_ABSTRACT;
        }
    }
    for entry in host::INTERFACE_STUBS {
        let class = vm
            .ensure_class_by_desc(entry.class)
            .map_err(|error| format!("宿主接口 stub 加载失败（{}）：{error}", entry.class))?;
        let Some(slot) = vm.classes.get_mut(class as usize) else {
            return Err(format!("宿主接口 stub 索引无效：{}", entry.class));
        };
        slot.is_interface = true;
        slot.is_abstract = true;
        slot.access_flags |= dexvm::vm::class::ACC_INTERFACE | dexvm::vm::class::ACC_ABSTRACT;
    }
    Ok(())
}

/// 把 dexvm 的未捕获异常还原成 `类名: 消息`，而不是笼统的 `uncaught java exception`。
fn describe_error(ctx: &mut Context, error: &dexvm::vm::error::JvmError) -> String {
    let dexvm::vm::error::JvmError::Uncaught(id) = error else {
        let text = error.to_string();
        // 加固 JAR 把真实爬虫类放在 `.so` 里、靠 native `getSpider` 解密装载；没有 Android 运行时无法执行。
        if text.contains("has no JNI bridge") {
            return "该 JAR 使用原生加固（依赖 .so），当前运行时不支持".to_owned();
        }
        if text.contains("not a dex file (bad magic)") {
            return "该 JAR 的 DEX 已加密，当前运行时不支持".to_owned();
        }
        return text;
    };
    let vm = ctx.vm();
    let object = vm.arena.objects.get(*id as usize);
    let class_name = object
        .and_then(|object| vm.classes.get(object.class as usize))
        .map(|class| java_class_name(vm.str_of(class.descriptor)))
        .unwrap_or_else(|| "java.lang.Throwable".to_owned());
    let message = object.and_then(|object| match &object.native {
        Some(Native::Throwable { message, .. }) => message.clone(),
        _ => None,
    });
    match message {
        Some(message) if !message.is_empty() => format!("{class_name}: {message}"),
        _ => format!("未捕获异常 {class_name}"),
    }
}

/// 把 `panic!` 的载荷还原成一行文本。
fn panic_message(panic: &Box<dyn std::any::Any + Send>) -> String {
    if let Some(text) = panic.downcast_ref::<&str>() {
        return (*text).to_owned();
    }
    if let Some(text) = panic.downcast_ref::<String>() {
        return text.clone();
    }
    "未知原因".to_owned()
}

fn java_class_name(descriptor: &str) -> String {
    descriptor
        .trim_start_matches('L')
        .trim_end_matches(';')
        .replace('/', ".")
}

fn to_jvalue(vm: &mut Vm, arg: &Arg) -> Result<JValue, dexvm::vm::error::JvmError> {
    Ok(match arg {
        Arg::Str(text) => vm.alloc_string(text),
        Arg::Bool(flag) => JValue::Int(i32::from(*flag)),
        Arg::List(items) => {
            let values = items
                .iter()
                .map(|item| vm.alloc_string(item))
                .collect::<Vec<_>>();
            vm.alloc_native(ARRAY_LIST_CLASS, Native::List(values))?
        }
        Arg::Map(map) => {
            let entries = map
                .iter()
                .map(|(key, value)| (vm.alloc_string(key), vm.alloc_string(value)))
                .collect::<Vec<_>>();
            vm.alloc_native(HASH_MAP_CLASS, Native::Map(entries))?
        }
    })
}

impl Spider for JarSpider {
    fn home_content(&mut self, filter: bool) -> Result<String, SpiderError> {
        self.call(
            "homeContent",
            "(Z)Ljava/lang/String;",
            vec![Arg::Bool(filter)],
            r#"{"class":[]}"#,
        )
    }

    fn home_video_content(&mut self) -> Result<String, SpiderError> {
        self.call(
            "homeVideoContent",
            "()Ljava/lang/String;",
            Vec::new(),
            r#"{"list":[]}"#,
        )
    }

    fn category_content(
        &mut self,
        tid: &str,
        page: &str,
        filter: bool,
        extend: &BTreeMap<String, String>,
    ) -> Result<String, SpiderError> {
        self.call(
            "categoryContent",
            "(Ljava/lang/String;Ljava/lang/String;ZLjava/util/HashMap;)Ljava/lang/String;",
            vec![
                Arg::Str(tid.to_owned()),
                Arg::Str(page.to_owned()),
                Arg::Bool(filter),
                Arg::Map(extend.clone()),
            ],
            r#"{"list":[]}"#,
        )
    }

    fn detail_content(&mut self, ids: &[String]) -> Result<String, SpiderError> {
        self.call(
            "detailContent",
            "(Ljava/util/List;)Ljava/lang/String;",
            vec![Arg::List(ids.to_vec())],
            r#"{"list":[]}"#,
        )
    }

    fn search_content(
        &mut self,
        key: &str,
        quick: bool,
        page: &str,
    ) -> Result<String, SpiderError> {
        self.call(
            "searchContent",
            "(Ljava/lang/String;ZLjava/lang/String;)Ljava/lang/String;",
            vec![
                Arg::Str(key.to_owned()),
                Arg::Bool(quick),
                Arg::Str(page.to_owned()),
            ],
            r#"{"list":[]}"#,
        )
    }

    fn player_content(
        &mut self,
        flag: &str,
        id: &str,
        vip_flags: &[String],
    ) -> Result<String, SpiderError> {
        self.call(
            "playerContent",
            "(Ljava/lang/String;Ljava/lang/String;Ljava/util/List;)Ljava/lang/String;",
            vec![
                Arg::Str(flag.to_owned()),
                Arg::Str(id.to_owned()),
                Arg::List(vip_flags.to_vec()),
            ],
            "{}",
        )
    }

    fn live_content(&mut self, url: &str) -> Result<String, SpiderError> {
        self.call(
            "liveContent",
            "(Ljava/lang/String;)Ljava/lang/String;",
            vec![Arg::Str(url.to_owned())],
            "",
        )
    }

    fn action(&mut self, action: &str) -> Result<String, SpiderError> {
        self.call(
            "action",
            "(Ljava/lang/String;)Ljava/lang/String;",
            vec![Arg::Str(action.to_owned())],
            "",
        )
    }

    fn proxy(&mut self, params: &BTreeMap<String, String>) -> Result<String, SpiderError> {
        self.call(
            "proxy",
            "(Ljava/util/HashMap;)Ljava/lang/String;",
            vec![Arg::Map(params.clone())],
            "",
        )
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn class_name_comes_from_api_or_explicit_override() {
        assert_eq!(
            resolve_class(None, "csp_Demo").unwrap(),
            "com.github.catvod.spider.Demo"
        );
        assert_eq!(
            resolve_class(Some("com.example.Site"), "csp_Demo").unwrap(),
            "com.example.Site"
        );
        assert!(resolve_class(None, "csp_").is_err());
        assert!(resolve_class(None, "https://example.com/a.jar").is_err());
    }
}
