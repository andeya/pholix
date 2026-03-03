#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, oneshot, Mutex};
use tracing::debug;

use crate::error::AppError;

/// Request to load a URL and extract content via WebView JS injection.
#[derive(Debug)]
pub struct WebViewTask {
    pub url: String,
    pub js_script: String,
    pub headers: Option<HashMap<String, String>>,
    pub timeout: Duration,
    pub response_tx: oneshot::Sender<Result<String, AppError>>,
}

/// Coordinates WebView tasks between Rust backend and Vue frontend.
/// Tasks are sent via channel; the frontend picks them up and executes.
pub struct WebViewBridge {
    task_tx: mpsc::Sender<WebViewTask>,
    active_count: Arc<Mutex<u32>>,
    max_concurrent: u32,
}

impl WebViewBridge {
    pub fn new(max_concurrent: u32) -> (Self, mpsc::Receiver<WebViewTask>) {
        let (tx, rx) = mpsc::channel(64);
        (
            Self {
                task_tx: tx,
                active_count: Arc::new(Mutex::new(0)),
                max_concurrent,
            },
            rx,
        )
    }

    pub async fn fetch(&self, url: &str, js_script: &str, timeout_secs: u64) -> Result<String, AppError> {
        let (resp_tx, resp_rx) = oneshot::channel();

        // Wait for a slot
        loop {
            let count = *self.active_count.lock().await;
            if count < self.max_concurrent {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }

        {
            let mut count = self.active_count.lock().await;
            *count += 1;
        }

        let task = WebViewTask {
            url: url.to_string(),
            js_script: js_script.to_string(),
            headers: None,
            timeout: Duration::from_secs(timeout_secs),
            response_tx: resp_tx,
        };

        self.task_tx
            .send(task)
            .await
            .map_err(|_| AppError::WebView("WebView bridge channel closed".into()))?;

        let result = tokio::time::timeout(Duration::from_secs(timeout_secs), resp_rx)
            .await
            .map_err(|_| AppError::Timeout(format!("WebView fetch timed out after {}s", timeout_secs)))?
            .map_err(|_| AppError::WebView("WebView response channel dropped".into()))?;

        {
            let mut count = self.active_count.lock().await;
            *count = count.saturating_sub(1);
        }

        debug!(url, "WebView fetch completed");
        result
    }

    pub async fn active_count(&self) -> u32 {
        *self.active_count.lock().await
    }
}

/// Default JS injection script template for extracting page content.
pub fn default_extraction_script(selector_script: &str) -> String {
    format!(
        r#"
(function() {{
    try {{
        const result = (function() {{ {} }})();
        return JSON.stringify(result);
    }} catch(e) {{
        return JSON.stringify({{ error: e.message }});
    }}
}})()
"#,
        selector_script
    )
}
