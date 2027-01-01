//! CatVod `Spider` 插件的线程安全句柄：主线程投递调用，工作线程按平台运行字节码。
//!
//! - 非 Android 原生端：[`crate::dex`] 用纯 Rust 的 `dexvm` 在进程内解释 DEX；
//! - Android：[`crate::art`] 交给系统运行时（ART），加固 JAR 的 `.so` 由系统 linker 加载；
//! - wasm32 没有 Java 运行时，Web 端 Jar 站点保持「当前平台不支持」。

use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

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
    Stop,
}

/// Java 爬虫：句柄线程安全，Java 运行时留在工作线程内。
pub struct JarSpider {
    sender: Sender<Job>,
    worker: Option<JoinHandle<()>>,
    class: String,
    api: String,
}

impl JarSpider {
    /// 加载 JAR 并调用 `init`；运行时按平台选择（见模块文档）。
    ///
    /// # Errors
    /// 类名无法确定、线程创建失败、JAR 加载失败或插件 `init` 抛异常。
    pub fn spawn(jar: &[u8], options: JarSpiderOptions) -> Result<Self, SpiderError> {
        let class = resolve_class(options.class.as_deref(), &options.api)?;
        #[cfg(not(target_os = "android"))]
        if let Some(reason) = unsupported_jar_reason(jar) {
            return Err(SpiderError::new(reason));
        }
        let (sender, jobs) = mpsc::channel();
        let (ready, started) = mpsc::channel();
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
                        WORKER(&jar, &class, init, jobs, ready)
                    }));
                    if outcome.is_err() {
                        let _ = ready_backup
                            .send(Err("Java 插件执行时崩溃（dexvm 内部错误）".to_owned()));
                    }
                }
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
