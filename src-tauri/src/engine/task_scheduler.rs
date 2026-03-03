#![allow(dead_code)]

use std::collections::HashSet;
use std::sync::Arc;

use tokio::sync::{Mutex, Semaphore};
use tracing::debug;

use crate::error::AppError;

/// Controls concurrency for fetch operations with URL deduplication and priority.
pub struct TaskScheduler {
    http_semaphore: Arc<Semaphore>,
    webview_semaphore: Arc<Semaphore>,
    active_urls: Arc<Mutex<HashSet<String>>>,
    priority_source: Arc<Mutex<Option<String>>>,
}

impl TaskScheduler {
    pub fn new(http_concurrency: usize, webview_concurrency: usize) -> Self {
        Self {
            http_semaphore: Arc::new(Semaphore::new(http_concurrency)),
            webview_semaphore: Arc::new(Semaphore::new(webview_concurrency)),
            active_urls: Arc::new(Mutex::new(HashSet::new())),
            priority_source: Arc::new(Mutex::new(None)),
        }
    }

    /// Acquire an HTTP fetch slot. Returns a guard that releases on drop.
    pub async fn acquire_http(&self) -> Result<tokio::sync::SemaphorePermit<'_>, AppError> {
        self.http_semaphore
            .acquire()
            .await
            .map_err(|_| AppError::Internal("HTTP semaphore closed".into()))
    }

    /// Acquire a WebView fetch slot.
    pub async fn acquire_webview(&self) -> Result<tokio::sync::SemaphorePermit<'_>, AppError> {
        self.webview_semaphore
            .acquire()
            .await
            .map_err(|_| AppError::Internal("WebView semaphore closed".into()))
    }

    /// Check and register URL to avoid duplicate fetches.
    /// Returns true if the URL was newly registered (not a duplicate).
    pub async fn try_register_url(&self, url: &str) -> bool {
        let mut urls = self.active_urls.lock().await;
        urls.insert(url.to_string())
    }

    /// Remove URL from active set when fetch completes.
    pub async fn release_url(&self, url: &str) {
        let mut urls = self.active_urls.lock().await;
        urls.remove(url);
    }

    /// Set the current priority source (the one user is actively viewing).
    pub async fn set_priority_source(&self, source_id: Option<String>) {
        let mut ps = self.priority_source.lock().await;
        *ps = source_id;
        debug!(source_id = ?*ps, "Priority source updated");
    }

    /// Check if a source is the current priority.
    pub async fn is_priority(&self, source_id: &str) -> bool {
        let ps = self.priority_source.lock().await;
        ps.as_deref() == Some(source_id)
    }
}
