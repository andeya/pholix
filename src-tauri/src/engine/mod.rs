pub mod cookie_manager;
pub mod dns;
pub mod http_client;
pub mod image_proxy;
pub mod task_scheduler;
pub mod webview_bridge;

use std::sync::Arc;
use std::time::{Duration, Instant};

use lru::LruCache;
use tokio::sync::Mutex;
use tracing::{debug, warn};

use crate::error::AppError;
use http_client::{FetchOptions, FetchResult, HttpClient};
use task_scheduler::TaskScheduler;
use webview_bridge::WebViewBridge;

const DEFAULT_CACHE_TTL_SECS: u64 = 300;
const DEFAULT_CACHE_CAPACITY: usize = 256;

/// Cached fetch result with expiry.
struct CachedResult {
    result: FetchResult,
    expires_at: Instant,
}

/// Unified engine facade combining HTTP, WebView, scheduler, and cache.
pub struct CrawlEngine {
    pub http: HttpClient,
    pub scheduler: TaskScheduler,
    pub webview: Arc<WebViewBridge>,
    cache: Arc<Mutex<LruCache<String, CachedResult>>>,
}

impl CrawlEngine {
    pub fn new(
        http_concurrency: usize,
        webview_concurrency: usize,
    ) -> Result<(Self, tokio::sync::mpsc::Receiver<webview_bridge::WebViewTask>), AppError> {
        let http = HttpClient::new()?;
        let scheduler = TaskScheduler::new(http_concurrency, webview_concurrency);
        let (webview, rx) = WebViewBridge::new(webview_concurrency as u32);
        let cache = Arc::new(Mutex::new(LruCache::new(
            std::num::NonZeroUsize::new(DEFAULT_CACHE_CAPACITY).unwrap(),
        )));

        Ok((
            Self {
                http,
                scheduler,
                webview: Arc::new(webview),
                cache,
            },
            rx,
        ))
    }

    /// Fetch with hybrid strategy: try HTTP first, fallback to WebView on anti-crawl.
    pub async fn fetch_hybrid(
        &self,
        url: &str,
        opts: &FetchOptions,
        js_script: Option<&str>,
    ) -> Result<FetchResult, AppError> {
        // Check cache first
        {
            let mut cache = self.cache.lock().await;
            if let Some(cached) = cache.get(url) {
                if cached.expires_at > Instant::now() {
                    debug!(url, "Cache hit");
                    return Ok(cached.result.clone());
                }
            }
        }

        // Try HTTP first
        let _permit = self.scheduler.acquire_http().await?;
        match self.http.fetch(url, opts).await {
            Ok(result) => {
                self.cache_result(url, &result).await;
                return Ok(result);
            }
            Err(e) => {
                if Self::should_fallback_to_webview(&e) {
                    warn!(url, error = %e, "HTTP failed, falling back to WebView");
                } else {
                    return Err(e);
                }
            }
        }
        drop(_permit);

        // Fallback to WebView
        let script = js_script.unwrap_or("return document.documentElement.outerHTML;");
        let _permit = self.scheduler.acquire_webview().await?;
        let body = self.webview.fetch(url, script, 15).await?;

        let result = FetchResult {
            body,
            status: 200,
            content_type: Some("text/html".into()),
            final_url: url.to_string(),
        };
        self.cache_result(url, &result).await;
        Ok(result)
    }

    /// Fetch with explicit channel selection.
    pub async fn fetch(
        &self,
        url: &str,
        method: &str,
        opts: &FetchOptions,
        js_script: Option<&str>,
    ) -> Result<FetchResult, AppError> {
        match method {
            "http" => {
                let _permit = self.scheduler.acquire_http().await?;
                let result = self.http.fetch(url, opts).await?;
                self.cache_result(url, &result).await;
                Ok(result)
            }
            "webview" => {
                let script = js_script.unwrap_or("return document.documentElement.outerHTML;");
                let _permit = self.scheduler.acquire_webview().await?;
                let body = self.webview.fetch(url, script, 15).await?;
                let result = FetchResult {
                    body,
                    status: 200,
                    content_type: Some("text/html".into()),
                    final_url: url.to_string(),
                };
                self.cache_result(url, &result).await;
                Ok(result)
            }
            _ => self.fetch_hybrid(url, opts, js_script).await,
        }
    }

    async fn cache_result(&self, url: &str, result: &FetchResult) {
        let mut cache = self.cache.lock().await;
        cache.put(
            url.to_string(),
            CachedResult {
                result: result.clone(),
                expires_at: Instant::now() + Duration::from_secs(DEFAULT_CACHE_TTL_SECS),
            },
        );
    }

    fn should_fallback_to_webview(err: &AppError) -> bool {
        matches!(err, AppError::AntiCrawl(_))
    }
}

impl Clone for FetchResult {
    fn clone(&self) -> Self {
        Self {
            body: self.body.clone(),
            status: self.status,
            content_type: self.content_type.clone(),
            final_url: self.final_url.clone(),
        }
    }
}
