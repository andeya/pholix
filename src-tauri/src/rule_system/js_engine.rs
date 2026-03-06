#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::Arc;

use rquickjs::{AsyncContext, AsyncRuntime, CatchResultExt, Function, Object, Value};
use std::time::Duration;
use tracing::debug;

use crate::engine::http_client::FetchOptions;
use crate::engine::CrawlEngine;
use crate::error::AppError;

const CRYPTO_JS_SOURCE: &str = include_str!("../../vendor/crypto-js.min.js");

const DEFAULT_TIMEOUT_SECS: u64 = 10;
const SPIDER_TIMEOUT_SECS: u64 = 30;

pub struct JsEngine {
    runtime: AsyncRuntime,
    context: AsyncContext,
}

impl JsEngine {
    pub async fn new() -> Result<Self, AppError> {
        let runtime = AsyncRuntime::new()
            .map_err(|e| AppError::Script(format!("Failed to create JS runtime: {:?}", e)))?;

        runtime.set_memory_limit(64 * 1024 * 1024).await;
        runtime.set_max_stack_size(1024 * 1024).await;

        let context = AsyncContext::full(&runtime)
            .await
            .map_err(|e| AppError::Script(format!("Failed to create JS context: {:?}", e)))?;

        context
            .with(|ctx| {
                inject_base_apis(&ctx)?;
                Ok::<_, AppError>(())
            })
            .await?;

        Ok(Self { runtime, context })
    }

    pub async fn eval(&self, script: &str) -> Result<String, AppError> {
        let script = script.to_string();

        let result = tokio::time::timeout(
            Duration::from_secs(DEFAULT_TIMEOUT_SECS),
            self.context.with(|ctx| {
                ctx.eval::<Value, _>(script.as_bytes())
                    .catch(&ctx)
                    .map_err(|e| AppError::Script(format!("JS eval error: {:?}", e)))
                    .and_then(|val| json_stringify(&ctx, val))
            }),
        )
        .await
        .map_err(|_| {
            AppError::Timeout(format!(
                "JS script timed out after {}s",
                DEFAULT_TIMEOUT_SECS
            ))
        })??;

        Ok(result)
    }

    pub async fn eval_script(&self, name: &str, source: &str) -> Result<String, AppError> {
        let source_owned = source.to_string();
        let name_owned = name.to_string();

        let result = tokio::time::timeout(
            Duration::from_secs(DEFAULT_TIMEOUT_SECS),
            self.context.with(|ctx| {
                ctx.eval::<Value, _>(source_owned.as_bytes())
                    .catch(&ctx)
                    .map_err(|e| {
                        AppError::Script(format!("JS script '{}' error: {:?}", name_owned, e))
                    })
                    .and_then(|val| json_stringify(&ctx, val))
            }),
        )
        .await
        .map_err(|_| AppError::Timeout(format!("JS script '{}' timed out", name)))??;

        Ok(result)
    }
}

/// Shared context for Spider execution — holds an AsyncRuntime and caches per-source contexts.
pub struct SpiderJsRuntime {
    runtime: AsyncRuntime,
    crawl_engine: Arc<CrawlEngine>,
}

impl SpiderJsRuntime {
    pub fn new(crawl_engine: Arc<CrawlEngine>) -> Result<Self, AppError> {
        let runtime = AsyncRuntime::new()
            .map_err(|e| AppError::Script(format!("Failed to create Spider runtime: {:?}", e)))?;
        Ok(Self {
            runtime,
            crawl_engine,
        })
    }

    pub async fn create_context(
        &self,
        source_name: &str,
        spider_js: &str,
        ext_config: &str,
    ) -> Result<SpiderContext, AppError> {
        self.runtime
            .set_memory_limit(64 * 1024 * 1024)
            .await;
        self.runtime
            .set_max_stack_size(1024 * 1024)
            .await;

        let context = AsyncContext::full(&self.runtime)
            .await
            .map_err(|e| AppError::Script(format!("Failed to create spider context: {:?}", e)))?;

        let engine = self.crawl_engine.clone();
        let src_name = source_name.to_string();

        context
            .with(|ctx| {
                inject_base_apis(&ctx)?;
                inject_log_api(&ctx, &src_name)?;
                inject_jsp_api(&ctx)?;
                inject_req_api(&ctx, engine)?;
                inject_crypto_js(&ctx)?;
                Ok::<_, AppError>(())
            })
            .await?;

        let spider_js_owned = spider_js.to_string();
        context
            .with(|ctx| {
                ctx.eval::<Value, _>(spider_js_owned.as_bytes())
                    .catch(&ctx)
                    .map_err(|e| {
                        AppError::Script(format!("Spider JS load error: {:?}", e))
                    })?;
                Ok::<_, AppError>(())
            })
            .await?;

        let ext_owned = ext_config.to_string();
        context
            .with(|ctx| {
                let init_script = format!(
                    r#"if (typeof init === 'function') {{ init("{}"); }}"#,
                    ext_owned.replace('\\', "\\\\").replace('"', "\\\"")
                );
                ctx.eval::<Value, _>(init_script.as_bytes())
                    .catch(&ctx)
                    .map_err(|e| AppError::Script(format!("Spider init() error: {:?}", e)))?;
                Ok::<_, AppError>(())
            })
            .await?;

        Ok(SpiderContext {
            context,
            source_name: source_name.to_string(),
        })
    }
}

pub struct SpiderContext {
    context: AsyncContext,
    pub source_name: String,
}

impl SpiderContext {
    pub async fn call_method(
        &self,
        method: &str,
        args_json: &str,
    ) -> Result<String, AppError> {
        let method_owned = method.to_string();
        let args_owned = args_json.to_string();

        let result = tokio::time::timeout(
            Duration::from_secs(SPIDER_TIMEOUT_SECS),
            self.context.with(|ctx| {
                let call_script = if args_owned.is_empty() {
                    format!("JSON.stringify({}())", method_owned)
                } else {
                    format!("JSON.stringify({}({}))", method_owned, args_owned)
                };
                ctx.eval::<Value, _>(call_script.as_bytes())
                    .catch(&ctx)
                    .map_err(|e| {
                        AppError::Script(format!(
                            "[{}] Spider method '{}' error: {:?}",
                            self.source_name, method_owned, e
                        ))
                    })
                    .and_then(|val| json_stringify(&ctx, val))
            }),
        )
        .await
        .map_err(|_| {
            AppError::Timeout(format!(
                "[{}] Spider method '{}' timed out after {}s",
                self.source_name, method, SPIDER_TIMEOUT_SECS
            ))
        })??;

        Ok(result)
    }
}

// ── Bridge API injection helpers ────────────────────────────────────

fn json_stringify<'a>(ctx: &rquickjs::Ctx<'a>, val: Value<'a>) -> Result<String, AppError> {
    ctx.json_stringify(val)
        .map_err(|e| AppError::Script(format!("JSON stringify error: {:?}", e)))
        .map(|opt| {
            opt.map(|s| s.to_string().unwrap_or_default())
                .unwrap_or_else(|| "null".to_string())
        })
}

fn inject_base_apis(ctx: &rquickjs::Ctx<'_>) -> Result<(), AppError> {
    let globals = ctx.globals();

    let console = Object::new(ctx.clone())
        .map_err(|e| AppError::Script(format!("Failed to create console: {:?}", e)))?;
    let log_fn = Function::new(ctx.clone(), |msg: String| {
        debug!(target: "js_engine", "{}", msg);
    })
    .map_err(|e| AppError::Script(format!("Failed to create log fn: {:?}", e)))?;
    console
        .set("log", log_fn)
        .map_err(|e| AppError::Script(format!("Failed to set console.log: {:?}", e)))?;
    globals
        .set("console", console)
        .map_err(|e| AppError::Script(format!("Failed to set console: {:?}", e)))?;

    let btoa = Function::new(ctx.clone(), |input: String| {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(input.as_bytes())
    })
    .map_err(|e| AppError::Script(format!("Failed to create btoa: {:?}", e)))?;
    globals
        .set("base64Encode", btoa)
        .map_err(|e| AppError::Script(format!("Failed to set base64Encode: {:?}", e)))?;

    let atob = Function::new(ctx.clone(), |input: String| -> String {
        use base64::Engine;
        match base64::engine::general_purpose::STANDARD.decode(input.as_bytes()) {
            Ok(bytes) => String::from_utf8(bytes).unwrap_or_default(),
            Err(_) => String::new(),
        }
    })
    .map_err(|e| AppError::Script(format!("Failed to create atob: {:?}", e)))?;
    globals
        .set("base64Decode", atob)
        .map_err(|e| AppError::Script(format!("Failed to set base64Decode: {:?}", e)))?;

    Ok(())
}

fn inject_log_api(ctx: &rquickjs::Ctx<'_>, source_name: &str) -> Result<(), AppError> {
    let globals = ctx.globals();
    let src = source_name.to_string();
    let src2 = source_name.to_string();

    let log_fn = Function::new(ctx.clone(), move |msg: String| {
        debug!(target: "spider", source = %src, "{}", msg);
    })
    .map_err(|e| AppError::Script(format!("Failed to create log: {:?}", e)))?;
    globals
        .set("log", log_fn)
        .map_err(|e| AppError::Script(format!("Failed to set log: {:?}", e)))?;

    let print_fn = Function::new(ctx.clone(), move |msg: String| {
        debug!(target: "spider", source = %src2, "{}", msg);
    })
    .map_err(|e| AppError::Script(format!("Failed to create print: {:?}", e)))?;
    globals
        .set("print", print_fn)
        .map_err(|e| AppError::Script(format!("Failed to set print: {:?}", e)))?;

    Ok(())
}

fn inject_jsp_api(ctx: &rquickjs::Ctx<'_>) -> Result<(), AppError> {
    let globals = ctx.globals();

    let jsp = Object::new(ctx.clone())
        .map_err(|e| AppError::Script(format!("Failed to create jsp: {:?}", e)))?;

    let get_elements_fn = Function::new(ctx.clone(), |html: String, selector: String| -> Vec<String> {
        let document = scraper::Html::parse_document(&html);
        match scraper::Selector::parse(&selector) {
            Ok(sel) => document.select(&sel).map(|el| el.html()).collect(),
            Err(_) => vec![],
        }
    })
    .map_err(|e| AppError::Script(format!("Failed to create getElements: {:?}", e)))?;
    jsp.set("getElements", get_elements_fn)
        .map_err(|e| AppError::Script(format!("Failed to set getElements: {:?}", e)))?;

    let get_text_fn = Function::new(ctx.clone(), |html: String, selector: String| -> String {
        let document = scraper::Html::parse_document(&html);
        match scraper::Selector::parse(&selector) {
            Ok(sel) => document
                .select(&sel)
                .next()
                .map(|el| el.text().collect::<String>())
                .unwrap_or_default(),
            Err(_) => String::new(),
        }
    })
    .map_err(|e| AppError::Script(format!("Failed to create getText: {:?}", e)))?;
    jsp.set("getText", get_text_fn)
        .map_err(|e| AppError::Script(format!("Failed to set getText: {:?}", e)))?;

    let get_attr_fn = Function::new(
        ctx.clone(),
        |html: String, selector: String, attr: String| -> String {
            let document = scraper::Html::parse_document(&html);
            match scraper::Selector::parse(&selector) {
                Ok(sel) => document
                    .select(&sel)
                    .next()
                    .and_then(|el| el.value().attr(&attr).map(String::from))
                    .unwrap_or_default(),
                Err(_) => String::new(),
            }
        },
    )
    .map_err(|e| AppError::Script(format!("Failed to create getAttr: {:?}", e)))?;
    jsp.set("getAttr", get_attr_fn)
        .map_err(|e| AppError::Script(format!("Failed to set getAttr: {:?}", e)))?;

    globals
        .set("jsp", jsp)
        .map_err(|e| AppError::Script(format!("Failed to set jsp: {:?}", e)))?;

    Ok(())
}

fn inject_req_api(
    ctx: &rquickjs::Ctx<'_>,
    crawl_engine: Arc<CrawlEngine>,
) -> Result<(), AppError> {
    let globals = ctx.globals();

    // req() is synchronous from Spider's perspective. TVBox spiders call req() and expect
    // a string result directly. We use a blocking approach: spawn the async fetch on the
    // tokio runtime and block the QuickJS thread waiting for it.
    // This works because QuickJS runs on its own thread via rquickjs.
    let req_fn = Function::new(ctx.clone(), move |url: String, options: rquickjs::Value<'_>| -> String {
        let engine = crawl_engine.clone();

        let mut method = "GET".to_string();
        let mut headers: Option<HashMap<String, String>> = None;
        let mut body: Option<String> = None;

        if let Some(obj) = options.as_object() {
            if let Ok(Some(m)) = obj.get::<_, Option<String>>("method") {
                method = m.to_uppercase();
            }
            if let Ok(Some(h)) = obj.get::<_, Option<rquickjs::Object>>("headers") {
                let mut map = HashMap::new();
                for key in h.keys::<String>() {
                    if let Ok(k) = key {
                        if let Ok(Some(v)) = h.get::<_, Option<String>>(&k) {
                            map.insert(k, v);
                        }
                    }
                }
                if !map.is_empty() {
                    headers = Some(map);
                }
            }
            if let Ok(Some(b)) = obj.get::<_, Option<String>>("body") {
                body = Some(b);
            }
        }

        let opts = FetchOptions {
            headers,
            user_agent: None,
            timeout: Some(15),
            encoding: None,
            cookies: None,
            referer: None,
            retry_count: None,
            http_method: Some(method.clone()),
            body,
        };

        let result = std::thread::scope(|_| {
            let handle = tokio::runtime::Handle::try_current();
            match handle {
                Ok(h) => {
                    tokio::task::block_in_place(|| {
                        h.block_on(async {
                            match engine.fetch(&url, "http", &opts, None).await {
                                Ok(resp) => resp.body,
                                Err(e) => {
                                    debug!(target: "spider", url = %url, error = %e, "req() failed");
                                    String::new()
                                }
                            }
                        })
                    })
                }
                Err(_) => {
                    debug!(target: "spider", "No tokio runtime for req()");
                    String::new()
                }
            }
        });

        result
    })
    .map_err(|e| AppError::Script(format!("Failed to create req: {:?}", e)))?;

    globals
        .set("req", req_fn)
        .map_err(|e| AppError::Script(format!("Failed to set req: {:?}", e)))?;

    Ok(())
}

fn inject_crypto_js(ctx: &rquickjs::Ctx<'_>) -> Result<(), AppError> {
    ctx.eval::<Value, _>(CRYPTO_JS_SOURCE.as_bytes())
        .catch(ctx)
        .map_err(|e| AppError::Script(format!("CryptoJS injection error: {:?}", e)))?;
    debug!(target: "spider", "CryptoJS injected");
    Ok(())
}
