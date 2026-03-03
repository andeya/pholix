#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::Arc;

use tokio::sync::RwLock;
use tracing::debug;

/// In-memory cookie store, backed by SQLite persistence (§5).
/// Keyed by (source_id, domain).
#[derive(Debug, Clone)]
pub struct CookieEntry {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    pub expires: Option<i64>,
    pub http_only: bool,
    pub secure: bool,
}

pub struct CookieManager {
    /// source_id -> domain -> vec of cookies
    store: Arc<RwLock<HashMap<String, HashMap<String, Vec<CookieEntry>>>>>,
}

impl CookieManager {
    pub fn new() -> Self {
        Self {
            store: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Get all cookies for a source+domain as a cookie header string.
    pub async fn get_cookie_header(&self, source_id: &str, domain: &str) -> Option<String> {
        let store = self.store.read().await;
        let cookies = store.get(source_id)?.get(domain)?;
        if cookies.is_empty() {
            return None;
        }
        let header = cookies
            .iter()
            .map(|c| format!("{}={}", c.name, c.value))
            .collect::<Vec<_>>()
            .join("; ");
        Some(header)
    }

    /// Store cookies for a source+domain.
    pub async fn set_cookies(&self, source_id: &str, domain: &str, cookies: Vec<CookieEntry>) {
        let mut store = self.store.write().await;
        let source_map = store.entry(source_id.to_string()).or_default();
        let domain_cookies = source_map.entry(domain.to_string()).or_default();

        for new_cookie in cookies {
            if let Some(existing) = domain_cookies.iter_mut().find(|c| c.name == new_cookie.name) {
                *existing = new_cookie;
            } else {
                domain_cookies.push(new_cookie);
            }
        }
        debug!(source_id, domain, "Cookies updated");
    }

    /// Clear all cookies for a source.
    pub async fn clear_source(&self, source_id: &str) {
        let mut store = self.store.write().await;
        store.remove(source_id);
        debug!(source_id, "Source cookies cleared");
    }

    /// Check if a source has any stored cookies.
    pub async fn has_cookies(&self, source_id: &str) -> bool {
        let store = self.store.read().await;
        store
            .get(source_id)
            .map(|m| m.values().any(|v| !v.is_empty()))
            .unwrap_or(false)
    }

    /// Remove expired cookies (current timestamp in seconds).
    pub async fn cleanup_expired(&self, now_secs: i64) {
        let mut store = self.store.write().await;
        for source_map in store.values_mut() {
            for cookies in source_map.values_mut() {
                cookies.retain(|c| {
                    c.expires.map(|exp| exp > now_secs).unwrap_or(true)
                });
            }
        }
    }
}
