#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use serde_json::Value;
use tokio::sync::{mpsc, oneshot};
use tracing::{debug, info};

use crate::engine::CrawlEngine;
use crate::error::AppError;
use crate::models::content::*;
use crate::models::rule::Rule;
use crate::rule_compat::ext_decoder;

use super::js_engine::{SpiderContext, SpiderJsRuntime};
use super::spider_cache::SpiderCache;
use super::spider_mapper::{
    map_class_to_categories, map_detail_content, map_list_to_content_items,
    map_player_content, parse_spider_json,
};

const CONTEXT_IDLE_TIMEOUT_SECS: u64 = 300;

enum SpiderRequest {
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

/// Thread-safe handle to the Spider actor. Send + Sync.
pub struct SpiderRuntime {
    sender: mpsc::Sender<SpiderRequest>,
}

impl SpiderRuntime {
    pub fn new(
        crawl_engine: Arc<CrawlEngine>,
        app_data_dir: &std::path::Path,
    ) -> Result<Self, AppError> {
        let (tx, rx) = mpsc::channel::<SpiderRequest>(32);

        let cache = SpiderCache::new(app_data_dir);
        let http_client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .danger_accept_invalid_certs(true)
            .build()
            .map_err(|e| AppError::Network(format!("Failed to create HTTP client: {}", e)))?;

        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("Failed to build spider tokio runtime");

            let local = tokio::task::LocalSet::new();
            local.block_on(&rt, async move {
                let mut worker = SpiderWorker::new(crawl_engine, cache, http_client);
                worker.run(rx).await;
            });
        });

        Ok(Self { sender: tx })
    }

    pub async fn execute_home(
        &self,
        rule: &Rule,
    ) -> Result<(Vec<Category>, Vec<ContentItem>), AppError> {
        let (tx, rx) = oneshot::channel();
        self.sender
            .send(SpiderRequest::Home {
                rule: rule.clone(),
                reply: tx,
            })
            .await
            .map_err(|_| AppError::Script("Spider worker shut down".into()))?;
        rx.await
            .map_err(|_| AppError::Script("Spider worker dropped reply".into()))?
    }

    pub async fn execute_category(
        &self,
        rule: &Rule,
        category_id: &str,
        page: u32,
    ) -> Result<Vec<ContentItem>, AppError> {
        let (tx, rx) = oneshot::channel();
        self.sender
            .send(SpiderRequest::Category {
                rule: rule.clone(),
                category_id: category_id.to_string(),
                page,
                reply: tx,
            })
            .await
            .map_err(|_| AppError::Script("Spider worker shut down".into()))?;
        rx.await
            .map_err(|_| AppError::Script("Spider worker dropped reply".into()))?
    }

    pub async fn execute_detail(
        &self,
        rule: &Rule,
        ids: &str,
    ) -> Result<ContentDetail, AppError> {
        let (tx, rx) = oneshot::channel();
        self.sender
            .send(SpiderRequest::Detail {
                rule: rule.clone(),
                ids: ids.to_string(),
                reply: tx,
            })
            .await
            .map_err(|_| AppError::Script("Spider worker shut down".into()))?;
        rx.await
            .map_err(|_| AppError::Script("Spider worker dropped reply".into()))?
    }

    pub async fn execute_search(
        &self,
        rule: &Rule,
        keyword: &str,
        page: u32,
    ) -> Result<Vec<ContentItem>, AppError> {
        let (tx, rx) = oneshot::channel();
        self.sender
            .send(SpiderRequest::Search {
                rule: rule.clone(),
                keyword: keyword.to_string(),
                page,
                reply: tx,
            })
            .await
            .map_err(|_| AppError::Script("Spider worker shut down".into()))?;
        rx.await
            .map_err(|_| AppError::Script("Spider worker dropped reply".into()))?
    }

    pub async fn execute_player(
        &self,
        rule: &Rule,
        flag: &str,
        id: &str,
    ) -> Result<PlayInfo, AppError> {
        let (tx, rx) = oneshot::channel();
        self.sender
            .send(SpiderRequest::Player {
                rule: rule.clone(),
                flag: flag.to_string(),
                id: id.to_string(),
                reply: tx,
            })
            .await
            .map_err(|_| AppError::Script("Spider worker shut down".into()))?;
        rx.await
            .map_err(|_| AppError::Script("Spider worker dropped reply".into()))?
    }
}

// ── Worker (runs on dedicated thread, owns non-Send rquickjs types) ─

struct CachedCtx {
    ctx: SpiderContext,
    last_used: Instant,
}

struct SpiderWorker {
    js_runtime: SpiderJsRuntime,
    contexts: HashMap<String, CachedCtx>,
    cache: SpiderCache,
    http_client: reqwest::Client,
}

impl SpiderWorker {
    fn new(
        crawl_engine: Arc<CrawlEngine>,
        cache: SpiderCache,
        http_client: reqwest::Client,
    ) -> Self {
        let js_runtime =
            SpiderJsRuntime::new(crawl_engine).expect("Failed to create SpiderJsRuntime");
        Self {
            js_runtime,
            contexts: HashMap::new(),
            cache,
            http_client,
        }
    }

    async fn run(&mut self, mut rx: mpsc::Receiver<SpiderRequest>) {
        while let Some(req) = rx.recv().await {
            match req {
                SpiderRequest::Home { rule, reply } => {
                    let result = self.handle_home(&rule).await;
                    let _ = reply.send(result);
                }
                SpiderRequest::Category {
                    rule,
                    category_id,
                    page,
                    reply,
                } => {
                    let result = self.handle_category(&rule, &category_id, page).await;
                    let _ = reply.send(result);
                }
                SpiderRequest::Detail { rule, ids, reply } => {
                    let result = self.handle_detail(&rule, &ids).await;
                    let _ = reply.send(result);
                }
                SpiderRequest::Search {
                    rule,
                    keyword,
                    page,
                    reply,
                } => {
                    let result = self.handle_search(&rule, &keyword, page).await;
                    let _ = reply.send(result);
                }
                SpiderRequest::Player {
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

    async fn ensure_context(&mut self, rule: &Rule) -> Result<(), AppError> {
        let source_id = &rule.id;

        if let Some(cached) = self.contexts.get(source_id) {
            if cached.last_used.elapsed().as_secs() < CONTEXT_IDLE_TIMEOUT_SECS {
                return Ok(());
            }
            self.contexts.remove(source_id);
        }

        let script_config = rule
            .script
            .as_ref()
            .ok_or_else(|| AppError::Rule("Rule has no script configuration".into()))?;

        let spider_js = self.load_spider_js(script_config).await?;
        let ext_raw = script_config.spider_ext.as_deref().unwrap_or("");
        let ext_decoded = ext_decoder::decode_ext(ext_raw);

        debug!(
            source = %rule.source.name,
            ext_len = ext_decoded.len(),
            "Creating spider context"
        );

        let ctx = self
            .js_runtime
            .create_context(&rule.source.name, &spider_js, &ext_decoded)
            .await?;

        self.contexts.insert(
            source_id.clone(),
            CachedCtx {
                ctx,
                last_used: Instant::now(),
            },
        );

        Ok(())
    }

    async fn load_spider_js(
        &self,
        config: &crate::models::rule::ScriptConfig,
    ) -> Result<String, AppError> {
        if let Some(inline) = &config.inline {
            if !inline.trim().is_empty() {
                return Ok(inline.clone());
            }
        }

        let file_url = config
            .file
            .as_deref()
            .ok_or_else(|| AppError::Rule("Spider script has no file URL".into()))?;

        if file_url.starts_with("http://") || file_url.starts_with("https://") {
            self.cache
                .download_and_cache(file_url, &self.http_client)
                .await
        } else {
            tokio::fs::read_to_string(file_url)
                .await
                .map_err(|e| AppError::Io(format!("Failed to read spider JS file: {}", e)))
        }
    }

    fn touch_and_get(&mut self, source_id: &str) -> Result<&SpiderContext, AppError> {
        let cached = self
            .contexts
            .get_mut(source_id)
            .ok_or_else(|| AppError::Script(format!("No spider context for '{}'", source_id)))?;
        cached.last_used = Instant::now();
        Ok(&cached.ctx)
    }

    async fn handle_home(
        &mut self,
        rule: &Rule,
    ) -> Result<(Vec<Category>, Vec<ContentItem>), AppError> {
        self.ensure_context(rule).await?;
        let ctx = self.touch_and_get(&rule.id)?;
        let json_str = ctx.call_method("homeContent", "true").await?;
        let json: Value = parse_spider_json(&json_str)?;
        let categories = map_class_to_categories(&json);
        let items = map_list_to_content_items(&json, &rule.id);
        debug!(
            source = %rule.source.name,
            categories = categories.len(),
            items = items.len(),
            "homeContent complete"
        );
        Ok((categories, items))
    }

    async fn handle_category(
        &mut self,
        rule: &Rule,
        category_id: &str,
        page: u32,
    ) -> Result<Vec<ContentItem>, AppError> {
        self.ensure_context(rule).await?;
        let ctx = self.touch_and_get(&rule.id)?;
        let args = format!(
            r#""{}",{},true,{{}}"#,
            category_id.replace('"', "\\\""),
            page
        );
        let json_str = ctx.call_method("categoryContent", &args).await?;
        let json: Value = parse_spider_json(&json_str)?;
        let items = map_list_to_content_items(&json, &rule.id);
        debug!(
            source = %rule.source.name,
            category = category_id,
            page,
            items = items.len(),
            "categoryContent complete"
        );
        Ok(items)
    }

    async fn handle_detail(
        &mut self,
        rule: &Rule,
        ids: &str,
    ) -> Result<ContentDetail, AppError> {
        self.ensure_context(rule).await?;
        let ctx = self.touch_and_get(&rule.id)?;
        let args = format!(r#""{}""#, ids.replace('"', "\\\""));
        let json_str = ctx.call_method("detailContent", &args).await?;
        let json: Value = parse_spider_json(&json_str)?;
        map_detail_content(&json, &rule.id)
    }

    async fn handle_search(
        &mut self,
        rule: &Rule,
        keyword: &str,
        page: u32,
    ) -> Result<Vec<ContentItem>, AppError> {
        self.ensure_context(rule).await?;
        let ctx = self.touch_and_get(&rule.id)?;
        let args = format!(
            r#""{}",false,{}"#,
            keyword.replace('"', "\\\""),
            page
        );
        let json_str = ctx.call_method("searchContent", &args).await?;
        let json: Value = parse_spider_json(&json_str)?;
        let items = map_list_to_content_items(&json, &rule.id);
        debug!(
            source = %rule.source.name,
            keyword,
            items = items.len(),
            "searchContent complete"
        );
        Ok(items)
    }

    async fn handle_player(
        &mut self,
        rule: &Rule,
        flag: &str,
        id: &str,
    ) -> Result<PlayInfo, AppError> {
        self.ensure_context(rule).await?;
        let ctx = self.touch_and_get(&rule.id)?;
        let args = format!(
            r#""{}","{}",[]"#,
            flag.replace('"', "\\\""),
            id.replace('"', "\\\"")
        );
        let json_str = ctx.call_method("playerContent", &args).await?;
        let json: Value = parse_spider_json(&json_str)?;
        map_player_content(&json)
    }

    fn evict_idle(&mut self) {
        let before = self.contexts.len();
        self.contexts.retain(|_, cached| {
            cached.last_used.elapsed().as_secs() < CONTEXT_IDLE_TIMEOUT_SECS
        });
        let evicted = before - self.contexts.len();
        if evicted > 0 {
            info!(
                evicted,
                remaining = self.contexts.len(),
                "Evicted idle spider contexts"
            );
        }
    }
}

// Result mappers and JSON parsing are in spider_mapper.rs
