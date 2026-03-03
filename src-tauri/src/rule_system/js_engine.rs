#![allow(dead_code)]

use rquickjs::{AsyncContext, AsyncRuntime, CatchResultExt, Function, Value};
use std::time::Duration;
use tracing::debug;

use crate::error::AppError;

const JS_TIMEOUT_SECS: u64 = 10;

/// QuickJS-based sandboxed JavaScript execution engine.
pub struct JsEngine {
    runtime: AsyncRuntime,
    context: AsyncContext,
}

impl JsEngine {
    pub async fn new() -> Result<Self, AppError> {
        let runtime = AsyncRuntime::new()
            .map_err(|e| AppError::Script(format!("Failed to create JS runtime: {:?}", e)))?;

        // Memory limit: 64MB
        runtime.set_memory_limit(64 * 1024 * 1024).await;
        // Max stack size: 1MB
        runtime.set_max_stack_size(1024 * 1024).await;

        let context = AsyncContext::full(&runtime)
            .await
            .map_err(|e| AppError::Script(format!("Failed to create JS context: {:?}", e)))?;

        // Register built-in APIs
        context
            .with(|ctx| {
                let globals = ctx.globals();

                // console.log
                let log_fn = Function::new(ctx.clone(), |msg: String| {
                    debug!(target: "js_engine", "{}", msg);
                })
                .map_err(|e| AppError::Script(format!("Failed to create log fn: {:?}", e)))?;

                let console = rquickjs::Object::new(ctx.clone())
                    .map_err(|e| AppError::Script(format!("Failed to create console: {:?}", e)))?;
                console
                    .set("log", log_fn)
                    .map_err(|e| AppError::Script(format!("Failed to set console.log: {:?}", e)))?;
                globals
                    .set("console", console)
                    .map_err(|e| AppError::Script(format!("Failed to set console: {:?}", e)))?;

                // encode/decode helpers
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

                Ok::<_, AppError>(())
            })
            .await?;

        Ok(Self { runtime, context })
    }

    /// Evaluate a JS script and return the result as a JSON string.
    pub async fn eval(&self, script: &str) -> Result<String, AppError> {
        let script = script.to_string();

        let result = tokio::time::timeout(
            Duration::from_secs(JS_TIMEOUT_SECS),
            self.context.with(|ctx| {
                ctx.eval::<Value, _>(script.as_bytes())
                    .catch(&ctx)
                    .map_err(|e| AppError::Script(format!("JS eval error: {:?}", e)))
                    .and_then(|val| {
                        ctx.json_stringify(val)
                            .map_err(|e| AppError::Script(format!("JSON stringify error: {:?}", e)))
                            .map(|opt| {
                                opt.map(|s| s.to_string().unwrap_or_default())
                                    .unwrap_or_else(|| "null".to_string())
                            })
                    })
            }),
        )
        .await
        .map_err(|_| AppError::Timeout(format!("JS script timed out after {}s", JS_TIMEOUT_SECS)))??;

        Ok(result)
    }

    /// Evaluate a JS script file content.
    pub async fn eval_script(&self, name: &str, source: &str) -> Result<String, AppError> {
        let source_owned = source.to_string();
        let name_owned = name.to_string();

        let result = tokio::time::timeout(
            Duration::from_secs(JS_TIMEOUT_SECS),
            self.context.with(|ctx| {
                ctx.eval::<Value, _>(source_owned.as_bytes())
                    .catch(&ctx)
                    .map_err(|e| {
                        AppError::Script(format!("JS script '{}' error: {:?}", name_owned, e))
                    })
                    .and_then(|val| {
                        ctx.json_stringify(val)
                            .map_err(|e| AppError::Script(format!("JSON stringify error: {:?}", e)))
                            .map(|opt| {
                                opt.map(|s| s.to_string().unwrap_or_default())
                                    .unwrap_or_else(|| "null".to_string())
                            })
                    })
            }),
        )
        .await
        .map_err(|_| AppError::Timeout(format!("JS script '{}' timed out", name)))??;

        Ok(result)
    }
}
