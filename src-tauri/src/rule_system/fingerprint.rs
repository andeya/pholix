use sha2::{Digest, Sha256};

use crate::models::rule::Rule;

/// Compute an implementation fingerprint for a rule based on its core
/// implementation fields (ignoring metadata like name, group, enabled).
/// Returns the first 32 hex chars of SHA-256 (128-bit).
pub fn compute_impl_hash(rule: &Rule) -> String {
    let mut hasher = Sha256::new();

    let is_spider = rule
        .script
        .as_ref()
        .map_or(false, |s| s.file.is_some() || s.spider_class.is_some());

    if is_spider {
        hasher.update(b"spider:");
        if let Some(ref sc) = rule.script {
            hasher.update(normalize_url(sc.file.as_deref().unwrap_or("")));
            hasher.update(b"|");
            hasher.update(sc.spider_class.as_deref().unwrap_or(""));
            hasher.update(b"|");
            hasher.update(sc.spider_ext.as_deref().unwrap_or(""));
        }
    } else {
        hasher.update(b"cms:");
        hasher.update(normalize_url(&rule.source.base_url));
        hasher.update(b"|");
        if let Ok(extraction_json) = serde_json::to_string(&rule.extraction) {
            hasher.update(extraction_json.as_bytes());
        }
        hasher.update(b"|");
        if let Some(ref search) = rule.search {
            hasher.update(search.url_template.as_bytes());
        }
    }

    let result = hasher.finalize();
    hex::encode(&result[..16])
}

fn normalize_url(url: &str) -> String {
    url.trim_end_matches('/').to_lowercase()
}

mod hex {
    pub fn encode(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{:02x}", b)).collect()
    }
}
