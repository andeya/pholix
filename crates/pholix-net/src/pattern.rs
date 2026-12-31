//! 主机匹配模式：`hosts` 映射、代理规则与请求头规则的共同语义（包含或整串正则）。
//!
//! 正则只在第一次遇到某个模式时编译并按模式缓存；逐请求匹配不再重复编译。

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use regex::Regex;

/// 模式缓存上限：配置里模式极多时清空重来，避免缓存无限增长。
const CACHE_LIMIT: usize = 512;

static CACHE: LazyLock<Mutex<HashMap<String, Option<Regex>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// 包含或整串正则；空模式命中所有 host。
pub(crate) fn host_matches(host: &str, pattern: &str) -> bool {
    let pattern = pattern.trim();
    if pattern.is_empty() || host.contains(pattern) {
        return true;
    }
    let mut cache = CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if cache.len() >= CACHE_LIMIT {
        cache.clear();
    }
    let compiled = cache
        .entry(pattern.to_owned())
        .or_insert_with(|| Regex::new(pattern).ok());
    compiled.as_ref().is_some_and(|regex| regex.is_match(host))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contains_short_circuits_and_regex_is_cached() {
        assert!(host_matches("api.example.com", "example"));
        assert!(host_matches("anything", "  "));
        assert!(host_matches(
            "cdn.example.com",
            r"^(?:.+\.)?cdn\.example\.com$"
        ));
        assert!(!host_matches("other.example", "example\\.com"));
        assert!(!host_matches("other.example", "(invalid"));
        // 第二次命中缓存，结果保持一致。
        assert!(host_matches(
            "cdn.example.com",
            r"^(?:.+\.)?cdn\.example\.com$"
        ));
        assert!(!host_matches("other.example", "(invalid"));
    }
}
