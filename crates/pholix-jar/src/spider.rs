//! CatVod `Spider` 插件的线程安全句柄：主线程投递调用，工作线程按平台运行字节码。
//!
//! - 非 Android 原生端：[`crate::dex`] 用纯 Rust 的 `dexvm` 在进程内解释 DEX；
//! - Android：[`crate::art`] 交给系统运行时（ART），加固 JAR 的 `.so` 由系统 linker 加载；
//! - wasm32 没有 Java 运行时，Web 端 Jar 站点保持「当前平台不支持」。

use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use pholix_spider::{Spider, SpiderError};

/// JAR 插件的类包名：`csp_Demo` → `com.github.catvod.spider.Demo`。
const SPIDER_PACKAGE: &str = "com.github.catvod.spider.";

/// 工作线程入口：加载 JAR、创建实例，就绪后回 `ready`，再逐个处理 `Job`。
pub(crate) type Worker =
    fn(&[u8], &str, Option<String>, Receiver<Job>, mpsc::Sender<Result<(), String>>);

/// 当前平台的工作线程：Android 走 ART，其余原生端走 dexvm。
#[cfg(not(target_os = "android"))]
pub(crate) const WORKER: Worker = crate::dex::run_dex;
#[cfg(target_os = "android")]
pub(crate) const WORKER: Worker = crate::art::run_art;

#[derive(Debug, Clone, Default)]
pub struct JarSpiderOptions {
    /// 站点 `api`（`csp_类名`），用于推断插件类名与诊断。
    pub api: String,
    /// 显式指定插件类全名（点号）；`None` 时按 `api` 推断。
    pub class: Option<String>,
    /// `init` 的 `extend` 原文；`None` 表示不调用 `init`。
    pub init: Option<String>,
}

pub(crate) enum Arg {
    Str(String),
    Bool(bool),
    List(Vec<String>),
    Map(BTreeMap<String, String>),
}

pub(crate) enum Job {
    Call {
        name: &'static str,
        sig: &'static str,
        args: Vec<Arg>,
        fallback: &'static str,
        reply: Sender<Result<String, String>>,
    },
    /// 站点的 `proxy(Map)`：返回 `Object[]{status, mime, InputStream, headers?}`，
    /// 其中 `InputStream` 以全局引用的形式交给宿主代理服务分块读取。
    /// 只有 Android 的 `JarSpider::proxy` 会构造它，其他平台没有 Java 流。
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    Proxy {
        params: BTreeMap<String, String>,
        reply: Sender<Result<ProxyReply, String>>,
    },
    Stop,
}

/// `proxy(Map)` 的返回值：流以外的字段已解析好，流留给调用方按块读取、读完释放。
pub(crate) struct ProxyReply {
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub status: i32,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub mime: String,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub headers: Option<BTreeMap<String, String>>,
    /// 站点返回的流，由平台层定义（见 `art::ProxyStream`），读完要释放。
    #[cfg(target_os = "android")]
    pub stream: Option<crate::art::ProxyStream>,
}

/// 卸载时等工作线程收尾的上限。
///
/// `Drop` 可能跑在 UI 线程：插件卡在一次网络或死循环里时不能一直等，
/// 超过这个时间就放手（线程自己跑到 `Stop` 或通道关闭后退出）。
const DROP_WAIT: Duration = Duration::from_millis(300);

/// 站点代理的跨线程句柄：宿主代理服务在自己的连接线程上用它调站点的 `proxy(Map)`，
/// 不经目录、不借用站点实例；发到同一个 Java 工作线程，与 `playerContent` 等调用串行。
#[cfg(target_os = "android")]
pub struct ProxyHandle {
    sender: Sender<Job>,
}

#[cfg(target_os = "android")]
impl ProxyHandle {
    /// 调站点的 `proxy(Map)`，见 [`crate::proxy`]（宿主代理服务）。
    ///
    /// # Errors
    /// Java 工作线程已退出、或站点调用抛异常时返回 [`SpiderError`]。
    pub fn proxy(
        &self,
        params: &BTreeMap<String, String>,
    ) -> Result<
        (
            i32,
            String,
            Option<BTreeMap<String, String>>,
            Option<crate::art::ProxyStream>,
        ),
        SpiderError,
    > {
        let (reply, answer) = mpsc::channel();
        self.sender
            .send(Job::Proxy {
                params: params.clone(),
                reply,
            })
            .map_err(|_| SpiderError::new("Java 工作线程已退出"))?;
        let result = answer
            .recv()
            .map_err(|_| SpiderError::new("Java 工作线程未返回结果"))?
            .map_err(SpiderError::new)?;
        Ok((result.status, result.mime, result.headers, result.stream))
    }
}

/// Java 爬虫：句柄线程安全，Java 运行时留在工作线程内。
pub struct JarSpider {
    sender: Sender<Job>,
    worker: Option<JoinHandle<()>>,
    done: Receiver<()>,
    class: String,
    api: String,
}

impl JarSpider {
    /// 加载 JAR 并调用 `init`；运行时按平台选择（见模块文档）。
    ///
    /// # Errors
    /// 类名无法确定、线程创建失败、JAR 加载失败或插件 `init` 抛异常。
    pub fn spawn(jar: &[u8], options: JarSpiderOptions) -> Result<Self, SpiderError> {
        Self::spawn_with_worker(jar, options, WORKER)
    }

    /// [`Self::spawn`] 的实现体：工作线程可替换，测试用它注入假运行时。
    fn spawn_with_worker(
        jar: &[u8],
        options: JarSpiderOptions,
        worker_fn: Worker,
    ) -> Result<Self, SpiderError> {
        let class = resolve_class(options.class.as_deref(), &options.api)?;
        #[cfg(not(target_os = "android"))]
        if let Some(reason) = unsupported_jar_reason(jar) {
            return Err(SpiderError::new(reason));
        }
        let (sender, jobs) = mpsc::channel();
        let (ready, started) = mpsc::channel();
        let (finished, done) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("pholix-jar".to_owned())
            .stack_size(4 * 1024 * 1024)
            .spawn({
                let jar = jar.to_vec();
                let class = class.clone();
                let init = options.init.clone();
                move || {
                    // dexvm 在坏数据上会 panic：把 panic 变成可读错误，而不是让 `ready` 永远不来。
                    let ready_backup = ready.clone();
                    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        worker_fn(&jar, &class, init, jobs, ready)
                    }));
                    if outcome.is_err() {
                        let _ = ready_backup
                            .send(Err("Java 插件执行时崩溃（dexvm 内部错误）".to_owned()));
                    }
                    // 让 `Drop` 知道线程已经收尾，不必再等。
                    let _ = finished.send(());
                }
            })
            .map_err(|error| SpiderError::new(format!("Java 工作线程启动失败：{error}")))?;
        match started.recv() {
            Ok(Ok(())) => Ok(Self {
                sender,
                worker: Some(worker),
                done,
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

    /// 取一个能跨线程调 `proxy(Map)` 的句柄，交给宿主代理服务做 `siteKey` 分发。
    #[cfg(target_os = "android")]
    #[must_use]
    pub fn proxy_handle(&self) -> ProxyHandle {
        ProxyHandle {
            sender: self.sender.clone(),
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
        let Some(worker) = self.worker.take() else {
            return;
        };
        // 线程先收尾再 `join`：卡在一次网络调用或死循环里时，不能一直占着调用方（可能是 UI 线程）。
        if self.done.recv_timeout(DROP_WAIT).is_ok() {
            let _ = worker.join();
        }
    }
}

/// 原子落盘：先写临时文件、置为只读，再 `rename` 覆盖目标。
///
/// 为什么要原子：写到一半被杀会留下半截 JAR，下次按内容哈希复用就会得到一个
/// 解析不了的缓存文件（“解析包时出现问题”）；`rename` 让目标要么是旧的完整文件，
/// 要么是新的完整文件。
///
/// # Errors
/// 临时文件写入、设权限或改名失败。
#[cfg(unix)]
#[cfg_attr(
    not(any(target_os = "android", test)),
    expect(
        dead_code,
        reason = "只有 Android 的 ART 宿主需要落盘 JAR，测试里验证行为"
    )
)]
pub(crate) fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;

    let temp = path.with_extension("tmp");
    std::fs::write(&temp, bytes)?;
    std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o444))?;
    std::fs::rename(&temp, path)
}

/// 非 Android 平台跑不了的 JAR：加固壳把真实类放在 `.so` / `.guard` 里，需要系统运行时加载原生库。
#[cfg(not(target_os = "android"))]
pub(crate) fn unsupported_jar_reason(jar: &[u8]) -> Option<String> {
    let Ok(mut archive) = zip::ZipArchive::new(std::io::Cursor::new(jar)) else {
        return None;
    };
    let guarded = (0..archive.len()).any(|index| {
        archive.by_index(index).is_ok_and(|entry| {
            entry.name().is_ok_and(|name| {
                name.starts_with("assets/") && (name.ends_with(".guard") || name.ends_with(".so"))
            })
        })
    });
    guarded.then(|| "该 JAR 使用原生加固（依赖 .so），仅 Android 支持".to_owned())
}

pub(crate) fn resolve_class(explicit: Option<&str>, api: &str) -> Result<String, SpiderError> {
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

    /// 合成一个只含指定条目的 JAR。
    fn jar_with(entries: &[(&str, &[u8])]) -> Vec<u8> {
        use std::io::Write;
        let mut buffer = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buffer);
            for (name, body) in entries {
                zip.start_file(*name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(body).unwrap();
            }
            zip.finish().unwrap();
        }
        buffer.into_inner()
    }

    #[test]
    fn guarded_jars_are_rejected_before_loading_on_non_android_platforms() {
        let plain = jar_with(&[("classes.dex", b"dex\n035\0")]);
        assert_eq!(unsupported_jar_reason(&plain), None);
        let guard = jar_with(&[
            ("classes.dex", b"dex\n035\0"),
            ("assets/ftyguard_v8.so", b"\x7fELF"),
            ("assets/ftyshinidie.guard", b"PK\x03\x04"),
        ]);
        let reason = unsupported_jar_reason(&guard).expect("guarded jar is unsupported");
        assert!(reason.contains("仅 Android"), "{reason}");
        assert!(unsupported_jar_reason(b"not a zip").is_none());
    }

    /// 假的工作线程：就绪后不读 `Job`，模拟卡在 Java 调用里。
    fn stalled_worker(
        _jar: &[u8],
        _class: &str,
        _init: Option<String>,
        _jobs: Receiver<Job>,
        ready: mpsc::Sender<Result<(), String>>,
    ) {
        let _ = ready.send(Ok(()));
        std::thread::sleep(std::time::Duration::from_secs(3));
    }

    #[test]
    fn drop_returns_without_waiting_for_a_stuck_worker() {
        let options = JarSpiderOptions {
            api: "csp_Demo".to_owned(),
            ..JarSpiderOptions::default()
        };
        let spider = JarSpider::spawn_with_worker(b"plain", options, stalled_worker)
            .expect("fake worker starts");
        let started = std::time::Instant::now();
        drop(spider);
        let elapsed = started.elapsed();
        assert!(
            elapsed < std::time::Duration::from_secs(1),
            "卸载卡住的工作线程花了 {elapsed:?}"
        );
    }

    /// 每次调用一个独立临时文件路径，避免测试间互相影响。
    fn temp_path(name: &str) -> std::path::PathBuf {
        let tag = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        std::env::temp_dir().join(format!("pholix-jar-{name}-{tag}.jar"))
    }

    #[test]
    fn atomic_write_replaces_a_truncated_cache_file() {
        let path = temp_path("truncated");
        std::fs::write(&path, b"half").expect("先放一个半截文件");
        write_atomic(&path, b"dex\n035\0payload").expect("落盘");
        assert_eq!(
            std::fs::read(&path).expect("读回"),
            b"dex\n035\0payload".to_vec()
        );
        assert!(!path.with_extension("tmp").exists(), "临时文件应已改名");
    }

    #[test]
    fn atomic_write_is_idempotent_and_leaves_the_file_read_only() {
        use std::os::unix::fs::PermissionsExt as _;

        let path = temp_path("idempotent");
        write_atomic(&path, b"same").expect("第一次落盘");
        write_atomic(&path, b"same").expect("第二次落盘");
        assert_eq!(std::fs::read(&path).expect("读回"), b"same".to_vec());
        let mode = std::fs::metadata(&path)
            .expect("元数据")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o444, "动态加载的 dex 文件必须不可写");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).expect("清理");
        let _ = std::fs::remove_file(path);
    }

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
