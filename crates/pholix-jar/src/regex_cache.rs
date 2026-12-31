//! 正则缓存：JAR 插件的 `replaceAll` / `containOrMatch` 会在逐条循环里反复用同一模式，
//! 按模式缓存编译结果，避免每条数据都重新编译一次正则。

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use regex::Regex;

/// 缓存上限：模式极多时清空重来，避免缓存无限增长。
const CACHE_LIMIT: usize = 256;

static CACHE: LazyLock<Mutex<HashMap<String, Option<Regex>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// 取（并缓存）模式对应的正则；非法模式返回 `None`，同样会被缓存。
pub(crate) fn compiled(pattern: &str) -> Option<Regex> {
    let mut cache = CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if cache.len() >= CACHE_LIMIT {
        cache.clear();
    }
    cache
        .entry(pattern.to_owned())
        .or_insert_with(|| Regex::new(pattern).ok())
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caches_valid_and_invalid_patterns() {
        assert!(compiled(r"\d+").is_some_and(|regex| regex.is_match("a12")));
        assert!(compiled("(invalid").is_none());
        // 第二次命中缓存，结果保持一致。
        assert!(compiled(r"\d+").is_some_and(|regex| regex.is_match("a12")));
        assert!(compiled("(invalid").is_none());
    }
}
