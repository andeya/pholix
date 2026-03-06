#![allow(dead_code)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use j4rs::{ClasspathEntry, InvocationArg, Jvm, JvmBuilder};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};
use tracing::{debug, info, warn};

use crate::error::AppError;
use crate::models::content::*;
use crate::models::rule::Rule;

use super::spider_cache::SpiderCache;
use super::spider_mapper::{
    map_class_to_categories, map_detail_content, map_list_to_content_items, map_player_content,
    parse_spider_json,
};

const CONTEXT_IDLE_TIMEOUT_SECS: u64 = 300;

enum JarSpiderRequest {
    Home {
        rule: Rule,
        reply: oneshot::Sender<Result<(Vec<Category>, Vec<ContentItem>), AppError>>,
    },
    Category {
        rule: Rule,
        category_id: String,
        page: u32,
        reply: oneshot::Sender<Result<Vec<ContentItem>, AppError>>,
    },
    Detail {
        rule: Rule,
        ids: String,
        reply: oneshot::Sender<Result<ContentDetail, AppError>>,
    },
    Search {
        rule: Rule,
        keyword: String,
        page: u32,
        reply: oneshot::Sender<Result<Vec<ContentItem>, AppError>>,
    },
    Player {
        rule: Rule,
        flag: String,
        id: String,
        reply: oneshot::Sender<Result<PlayInfo, AppError>>,
    },
}

/// Thread-safe handle to the JAR Spider actor. Send + Sync.
pub struct JarSpiderRuntime {
    sender: mpsc::Sender<JarSpiderRequest>,
    available: Arc<AtomicBool>,
}

impl JarSpiderRuntime {
    pub fn new(bridge_jar_path: PathBuf, app_data_dir: &Path) -> Result<Self, AppError> {
        let jre_info = super::jre_detect::detect_jre();
        let available = Arc::new(AtomicBool::new(jre_info.is_some()));

        if jre_info.is_none() {
            warn!("No JRE detected — JAR Spider support disabled");
        } else {
            let info = jre_info.as_ref().unwrap();
            info!(
                java_home = %info.java_home.display(),
                version = info.version_major,
                "JRE detected, JAR Spider support enabled"
            );
        }

        let (tx, rx) = mpsc::channel::<JarSpiderRequest>(32);
        let cache = SpiderCache::new(app_data_dir);
        let http_client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .danger_accept_invalid_certs(true)
            .build()
            .map_err(|e| AppError::Network(format!("Failed to create HTTP client: {}", e)))?;

        let avail_clone = available.clone();
        let data_dir = app_data_dir.to_path_buf();

        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("Failed to build jar spider tokio runtime");

            rt.block_on(async move {
                let mut worker = JarSpiderWorker::new(
                    bridge_jar_path,
                    data_dir,
                    cache,
                    http_client,
                    avail_clone,
                );
                worker.run(rx).await;
            });
        });

        Ok(Self {
            sender: tx,
            available,
        })
    }

    pub fn is_available(&self) -> bool {
        self.available.load(Ordering::Relaxed)
    }

    pub async fn execute_home(
        &self,
        rule: &Rule,
    ) -> Result<(Vec<Category>, Vec<ContentItem>), AppError> {
        if !self.is_available() {
            return Err(AppError::Script(
                "JAR Spider 不可用：系统未检测到 JRE，请安装 Java 8+ 后重启应用".into(),
            ));
        }
        let (tx, rx) = oneshot::channel();
        self.sender
            .send(JarSpiderRequest::Home {
                rule: rule.clone(),
                reply: tx,
            })
            .await
            .map_err(|_| AppError::Script("JAR Spider worker shut down".into()))?;
        rx.await
            .map_err(|_| AppError::Script("JAR Spider worker dropped reply".into()))?
    }

    pub async fn execute_category(
        &self,
        rule: &Rule,
        category_id: &str,
        page: u32,
    ) -> Result<Vec<ContentItem>, AppError> {
        if !self.is_available() {
            return Err(AppError::Script("JAR Spider 不可用：需要安装 JRE".into()));
        }
        let (tx, rx) = oneshot::channel();
        self.sender
            .send(JarSpiderRequest::Category {
                rule: rule.clone(),
                category_id: category_id.to_string(),
                page,
                reply: tx,
            })
            .await
            .map_err(|_| AppError::Script("JAR Spider worker shut down".into()))?;
        rx.await
            .map_err(|_| AppError::Script("JAR Spider worker dropped reply".into()))?
    }

    pub async fn execute_detail(&self, rule: &Rule, ids: &str) -> Result<ContentDetail, AppError> {
        if !self.is_available() {
            return Err(AppError::Script("JAR Spider 不可用：需要安装 JRE".into()));
        }
        let (tx, rx) = oneshot::channel();
        self.sender
            .send(JarSpiderRequest::Detail {
                rule: rule.clone(),
                ids: ids.to_string(),
                reply: tx,
            })
            .await
            .map_err(|_| AppError::Script("JAR Spider worker shut down".into()))?;
        rx.await
            .map_err(|_| AppError::Script("JAR Spider worker dropped reply".into()))?
    }

    pub async fn execute_search(
        &self,
        rule: &Rule,
        keyword: &str,
        page: u32,
    ) -> Result<Vec<ContentItem>, AppError> {
        if !self.is_available() {
            return Err(AppError::Script("JAR Spider 不可用：需要安装 JRE".into()));
        }
        let (tx, rx) = oneshot::channel();
        self.sender
            .send(JarSpiderRequest::Search {
                rule: rule.clone(),
                keyword: keyword.to_string(),
                page,
                reply: tx,
            })
            .await
            .map_err(|_| AppError::Script("JAR Spider worker shut down".into()))?;
        rx.await
            .map_err(|_| AppError::Script("JAR Spider worker dropped reply".into()))?
    }

    pub async fn execute_player(
        &self,
        rule: &Rule,
        flag: &str,
        id: &str,
    ) -> Result<PlayInfo, AppError> {
        if !self.is_available() {
            return Err(AppError::Script("JAR Spider 不可用：需要安装 JRE".into()));
        }
        let (tx, rx) = oneshot::channel();
        self.sender
            .send(JarSpiderRequest::Player {
                rule: rule.clone(),
                flag: flag.to_string(),
                id: id.to_string(),
                reply: tx,
            })
            .await
            .map_err(|_| AppError::Script("JAR Spider worker shut down".into()))?;
        rx.await
            .map_err(|_| AppError::Script("JAR Spider worker dropped reply".into()))?
    }
}

// ── Worker (runs on dedicated thread, owns JVM) ─────────────────────

struct CachedJarSpider {
    last_used: Instant,
}

struct JarSpiderWorker {
    jvm: Option<Jvm>,
    bridge_jar_path: PathBuf,
    data_dir: PathBuf,
    spiders: HashMap<String, CachedJarSpider>,
    cache: SpiderCache,
    http_client: reqwest::Client,
    available: Arc<AtomicBool>,
}

impl JarSpiderWorker {
    fn new(
        bridge_jar_path: PathBuf,
        data_dir: PathBuf,
        cache: SpiderCache,
        http_client: reqwest::Client,
        available: Arc<AtomicBool>,
    ) -> Self {
        Self {
            jvm: None,
            bridge_jar_path,
            data_dir,
            spiders: HashMap::new(),
            cache,
            http_client,
            available,
        }
    }

    async fn run(&mut self, mut rx: mpsc::Receiver<JarSpiderRequest>) {
        while let Some(req) = rx.recv().await {
            match req {
                JarSpiderRequest::Home { rule, reply } => {
                    let result = self.handle_home(&rule).await;
                    let _ = reply.send(result);
                }
                JarSpiderRequest::Category {
                    rule,
                    category_id,
                    page,
                    reply,
                } => {
                    let result = self.handle_category(&rule, &category_id, page).await;
                    let _ = reply.send(result);
                }
                JarSpiderRequest::Detail { rule, ids, reply } => {
                    let result = self.handle_detail(&rule, &ids).await;
                    let _ = reply.send(result);
                }
                JarSpiderRequest::Search {
                    rule,
                    keyword,
                    page,
                    reply,
                } => {
                    let result = self.handle_search(&rule, &keyword, page).await;
                    let _ = reply.send(result);
                }
                JarSpiderRequest::Player {
                    rule,
                    flag,
                    id,
                    reply,
                } => {
                    let result = self.handle_player(&rule, &flag, &id).await;
                    let _ = reply.send(result);
                }
            }
            self.evict_idle();
        }
    }

    fn ensure_jvm(&mut self) -> Result<&Jvm, AppError> {
        if self.jvm.is_some() {
            return Ok(self.jvm.as_ref().unwrap());
        }

        info!("Starting JVM for JAR Spider support...");
        let start = Instant::now();

        let bridge_entry = ClasspathEntry::new(
            self.bridge_jar_path
                .to_str()
                .ok_or_else(|| AppError::Script("Invalid bridge JAR path".into()))?,
        );

        let jvm = JvmBuilder::new()
            .classpath_entry(bridge_entry)
            .build()
            .map_err(|e| {
                self.available.store(false, Ordering::Relaxed);
                AppError::Script(format!("JVM 启动失败: {}. 请确认已安装 JRE 8+", e))
            })?;

        info!(
            elapsed_ms = start.elapsed().as_millis(),
            "JVM started successfully"
        );
        self.jvm = Some(jvm);
        Ok(self.jvm.as_ref().unwrap())
    }

    async fn ensure_spider(&mut self, rule: &Rule) -> Result<(), AppError> {
        let source_id = &rule.id;

        if let Some(cached) = self.spiders.get(source_id) {
            if cached.last_used.elapsed().as_secs() < CONTEXT_IDLE_TIMEOUT_SECS {
                return Ok(());
            }
            // Expired — unregister from Java side before recreating
            self.unregister_spider(source_id);
            self.spiders.remove(source_id);
        }

        let script_config = rule
            .script
            .as_ref()
            .ok_or_else(|| AppError::Rule("Rule has no script configuration".into()))?;

        let jar_url = script_config
            .file
            .as_ref()
            .ok_or_else(|| AppError::Rule("Script has no file URL".into()))?;

        let spider_class = script_config
            .spider_class
            .as_ref()
            .ok_or_else(|| AppError::Rule("Script has no spider_class".into()))?;

        let ext = script_config.spider_ext.as_deref().unwrap_or("");

        let local_jar = self.download_spider_jar(jar_url).await?;
        self.load_and_register_spider(&local_jar, spider_class, ext, source_id)?;

        debug!(
            source = %rule.source.name,
            class = spider_class,
            "JAR Spider instance created and registered"
        );

        self.spiders.insert(
            source_id.clone(),
            CachedJarSpider {
                last_used: Instant::now(),
            },
        );

        Ok(())
    }

    async fn download_spider_jar(&self, url: &str) -> Result<PathBuf, AppError> {
        let jar_cache_dir = self.data_dir.join("jar_spider_cache");
        tokio::fs::create_dir_all(&jar_cache_dir)
            .await
            .map_err(|e| AppError::Io(format!("Failed to create JAR cache dir: {}", e)))?;

        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let mut hasher = DefaultHasher::new();
        url.hash(&mut hasher);
        let filename = format!("{:016x}.jar", hasher.finish());
        let jar_path = jar_cache_dir.join(&filename);

        if jar_path.exists() {
            debug!(url, path = %jar_path.display(), "Using cached spider JAR");
            return Ok(jar_path);
        }

        info!(url, "Downloading spider JAR...");
        let resp = self
            .http_client
            .get(url)
            .header(
                "User-Agent",
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
            )
            .timeout(std::time::Duration::from_secs(60))
            .send()
            .await
            .map_err(|e| AppError::Network(format!("Failed to download spider JAR: {}", e)))?;

        if !resp.status().is_success() {
            return Err(AppError::Network(format!(
                "Spider JAR download failed: HTTP {}",
                resp.status()
            )));
        }

        let bytes = resp
            .bytes()
            .await
            .map_err(|e| AppError::Network(format!("Failed to read spider JAR body: {}", e)))?;

        if bytes.is_empty() {
            return Err(AppError::Parse("Spider JAR file is empty".into()));
        }

        tokio::fs::write(&jar_path, &bytes)
            .await
            .map_err(|e| AppError::Io(format!("Failed to cache spider JAR: {}", e)))?;

        info!(url, path = %jar_path.display(), size_kb = bytes.len() / 1024, "Spider JAR cached");
        Ok(jar_path)
    }

    /// Load a Spider JAR and register it in Java-side registry.
    /// No JNI GlobalRef is returned to Rust — all Spider references stay in Java.
    fn load_and_register_spider(
        &mut self,
        jar_path: &Path,
        class_name: &str,
        ext: &str,
        source_id: &str,
    ) -> Result<(), AppError> {
        let jar_path_str = jar_path
            .to_str()
            .ok_or_else(|| AppError::Script("Invalid JAR path".into()))?
            .to_string();

        let cache_dir_str = self
            .data_dir
            .join("jar_cache")
            .to_str()
            .unwrap_or("/tmp/pholix_cache")
            .to_string();
        let files_dir_str = self
            .data_dir
            .join("jar_files")
            .to_str()
            .unwrap_or("/tmp/pholix_files")
            .to_string();

        std::fs::create_dir_all(&cache_dir_str).ok();
        std::fs::create_dir_all(&files_dir_str).ok();

        let bare_name = class_name.strip_prefix("csp_").unwrap_or(class_name);
        let full_class = if bare_name.contains('.') {
            bare_name.to_string()
        } else {
            format!("com.github.catvod.spider.{}", bare_name)
        };

        let jvm = self.ensure_jvm()?;

        let result = jvm
            .invoke_static(
                "com.pholix.bridge.SpiderLoader",
                "loadAndRegister",
                &[
                    str_arg(&jar_path_str)?,
                    str_arg(&full_class)?,
                    str_arg(&cache_dir_str)?,
                    str_arg(&files_dir_str)?,
                    str_arg(ext)?,
                    str_arg(source_id)?,
                ],
            )
            .map_err(|e| {
                AppError::Script(format!(
                    "Spider 加载失败 (class={}, jar={}): {}",
                    full_class, jar_path_str, e
                ))
            })?;

        let status: String = jvm.to_rust(result).map_err(|e| {
            AppError::Script(format!(
                "Spider 加载结果获取失败 (class={}, jar={}): {}",
                full_class, jar_path_str, e
            ))
        })?;

        if let Some(err_msg) = status.strip_prefix("error:") {
            return Err(AppError::Script(format!(
                "Spider 加载失败 (class={}, jar={}): {}",
                full_class, jar_path_str, err_msg
            )));
        }

        info!(
            source_id,
            class = full_class,
            "Spider loaded and registered in Java registry"
        );

        Ok(())
    }

    fn unregister_spider(&self, source_id: &str) {
        if let Some(jvm) = &self.jvm {
            if let Ok(arg) = InvocationArg::try_from(source_id) {
                let _ = jvm.invoke_static("com.pholix.bridge.SpiderInvoker", "unregister", &[arg]);
            }
        }
    }

    /// Call a SpiderInvoker static method using sourceId lookup (no JNI GlobalRef cloning).
    fn invoke_via_bridge(
        &mut self,
        source_id: &str,
        bridge_method: &str,
        extra_args: Vec<InvocationArg>,
    ) -> Result<String, AppError> {
        let jvm = self
            .jvm
            .as_ref()
            .ok_or_else(|| AppError::Script("JVM not initialized".into()))?;

        let cached = self
            .spiders
            .get_mut(source_id)
            .ok_or_else(|| AppError::Script(format!("No cached spider for {}", source_id)))?;
        cached.last_used = Instant::now();

        let mut args = vec![str_arg(source_id)?];
        args.extend(extra_args);

        let result = jvm
            .invoke_static(
                "com.pholix.bridge.SpiderInvoker",
                bridge_method,
                args.as_slice(),
            )
            .map_err(|e| {
                AppError::Script(format!("SpiderInvoker.{}() 失败: {}", bridge_method, e))
            })?;

        let json_str: String = jvm
            .to_rust(result)
            .map_err(|e| AppError::Script(format!("结果转换失败: {}", e)))?;

        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&json_str) {
            if let Some(err_msg) = val.get("__error").and_then(|v| v.as_str()) {
                return Err(AppError::Script(format!(
                    "Spider {} 异常: {}",
                    bridge_method, err_msg
                )));
            }
        }

        Ok(json_str)
    }

    async fn handle_home(
        &mut self,
        rule: &Rule,
    ) -> Result<(Vec<Category>, Vec<ContentItem>), AppError> {
        self.ensure_spider(rule).await?;

        let args = vec![str_arg("true")?];
        let json_str = self.invoke_via_bridge(&rule.id, "callHome", args)?;

        let json: Value = parse_spider_json(&json_str)?;
        let categories = map_class_to_categories(&json);
        let items = map_list_to_content_items(&json, &rule.id);

        debug!(source = %rule.source.name, categories = categories.len(), items = items.len(), "JAR homeContent complete");
        Ok((categories, items))
    }

    async fn handle_category(
        &mut self,
        rule: &Rule,
        category_id: &str,
        page: u32,
    ) -> Result<Vec<ContentItem>, AppError> {
        self.ensure_spider(rule).await?;

        let pg_str = page.to_string();
        let args = vec![
            str_arg(category_id)?,
            str_arg(&pg_str)?,
            str_arg("true")?,
            str_arg("{}")?,
        ];
        let json_str = self.invoke_via_bridge(&rule.id, "callCategory", args)?;

        let json: Value = parse_spider_json(&json_str)?;
        let items = map_list_to_content_items(&json, &rule.id);

        debug!(source = %rule.source.name, category = category_id, page, items = items.len(), "JAR categoryContent complete");
        Ok(items)
    }

    async fn handle_detail(&mut self, rule: &Rule, ids: &str) -> Result<ContentDetail, AppError> {
        self.ensure_spider(rule).await?;

        let args = vec![str_arg(ids)?];
        let json_str = self.invoke_via_bridge(&rule.id, "callDetail", args)?;

        let json: Value = parse_spider_json(&json_str)?;
        map_detail_content(&json, &rule.id)
    }

    async fn handle_search(
        &mut self,
        rule: &Rule,
        keyword: &str,
        page: u32,
    ) -> Result<Vec<ContentItem>, AppError> {
        self.ensure_spider(rule).await?;

        let pg_str = page.to_string();
        let args = vec![str_arg(keyword)?, str_arg("false")?, str_arg(&pg_str)?];
        let json_str = self.invoke_via_bridge(&rule.id, "callSearch", args)?;

        let json: Value = parse_spider_json(&json_str)?;
        let items = map_list_to_content_items(&json, &rule.id);

        debug!(source = %rule.source.name, keyword, items = items.len(), "JAR searchContent complete");
        Ok(items)
    }

    async fn handle_player(
        &mut self,
        rule: &Rule,
        flag: &str,
        id: &str,
    ) -> Result<PlayInfo, AppError> {
        self.ensure_spider(rule).await?;

        let args = vec![str_arg(flag)?, str_arg(id)?, str_arg("")?];
        let json_str = self.invoke_via_bridge(&rule.id, "callPlayer", args)?;

        let json: Value = parse_spider_json(&json_str)?;
        map_player_content(&json)
    }

    fn evict_idle(&mut self) {
        let expired: Vec<String> = self
            .spiders
            .iter()
            .filter(|(_, cached)| cached.last_used.elapsed().as_secs() >= CONTEXT_IDLE_TIMEOUT_SECS)
            .map(|(k, _)| k.clone())
            .collect();

        for source_id in &expired {
            self.unregister_spider(source_id);
            self.spiders.remove(source_id);
        }

        if !expired.is_empty() {
            info!(
                evicted = expired.len(),
                remaining = self.spiders.len(),
                "Evicted idle JAR spider instances"
            );
        }
    }
}

fn jvm_error(operation: &str, e: j4rs::errors::J4RsError) -> AppError {
    AppError::Script(format!("JVM {} 失败: {}", operation, e))
}

fn str_arg(s: &str) -> Result<InvocationArg, AppError> {
    InvocationArg::try_from(s).map_err(|e| AppError::Script(e.to_string()))
}
