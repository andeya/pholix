//! TV `/cache` 的持久键值存储。
//!
//! TV 用 SharedPreferences 存 `cache_<rule>_<key>`；这里落一个 JSON 文件，进程重启后仍可读。
//! 规则与键都限制长度，值上限 1 MiB，避免外部客户端把服务当网盘。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::{Request, Response};

const MAX_RULE: usize = 64;
const MAX_KEY: usize = 256;
const MAX_VALUE: usize = 1024 * 1024;
const SEPARATOR: char = '\u{1f}';

/// 线程安全的持久缓存；`path` 为空时只保存在内存。
#[derive(Debug)]
pub struct CacheStore {
    path: Option<PathBuf>,
    entries: Mutex<BTreeMap<String, String>>,
}

impl CacheStore {
    /// 打开（或创建）缓存文件；读取失败时从空表开始。
    #[must_use]
    pub fn open(path: Option<PathBuf>) -> Self {
        let entries = path.as_deref().and_then(read_entries).unwrap_or_default();
        Self {
            path,
            entries: Mutex::new(entries),
        }
    }

    /// 读取一个值。
    #[must_use]
    pub fn get(&self, rule: &str, key: &str) -> Option<String> {
        self.entries
            .lock()
            .ok()?
            .get(&composite(rule, key))
            .cloned()
    }

    /// 写入并落盘；值超限返回 `false`。
    pub fn set(&self, rule: &str, key: &str, value: &str) -> bool {
        if !valid_rule(rule) || !valid_name(key, MAX_KEY) || value.len() > MAX_VALUE {
            return false;
        }
        let Ok(mut entries) = self.entries.lock() else {
            return false;
        };
        entries.insert(composite(rule, key), value.to_owned());
        self.persist(&entries)
    }

    /// 删除并落盘；键不存在也算成功。
    pub fn delete(&self, rule: &str, key: &str) -> bool {
        if !valid_rule(rule) || !valid_name(key, MAX_KEY) {
            return false;
        }
        let Ok(mut entries) = self.entries.lock() else {
            return false;
        };
        entries.remove(&composite(rule, key));
        self.persist(&entries)
    }

    fn persist(&self, entries: &BTreeMap<String, String>) -> bool {
        let Some(path) = self.path.as_deref() else {
            return true;
        };
        let Some(parent) = path.parent() else {
            return false;
        };
        if std::fs::create_dir_all(parent).is_err() {
            return false;
        }
        let json = serde_json::to_vec(entries).unwrap_or_default();
        let temp = path.with_extension("tmp");
        if std::fs::write(&temp, json).is_err() {
            return false;
        }
        #[cfg(windows)]
        let _ = std::fs::remove_file(path);
        std::fs::rename(&temp, path)
            .inspect_err(|_| {
                let _ = std::fs::remove_file(&temp);
            })
            .is_ok()
    }
}

fn composite(rule: &str, key: &str) -> String {
    format!("{rule}{SEPARATOR}{key}")
}

fn valid_name(value: &str, max: usize) -> bool {
    !value.is_empty() && value.len() <= max && !value.contains(SEPARATOR)
}

fn valid_rule(value: &str) -> bool {
    value.len() <= MAX_RULE && !value.contains(SEPARATOR)
}

fn read_entries(path: &Path) -> Option<BTreeMap<String, String>> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// 处理 `/cache`：`do=get|set|del`，参数 `rule`/`key`/`value`。
#[must_use]
pub fn handle(request: &Request, store: &CacheStore) -> Response {
    if request.path != "/cache" {
        return Response::text(404, "text/plain", "not found");
    }
    if request.method != "GET" && request.method != "POST" {
        return Response::text(405, "text/plain", "GET or POST required");
    }
    let rule = request.query.get("rule").map_or("", String::as_str);
    let key = request.query.get("key").map_or("", String::as_str);
    if !valid_name(key, MAX_KEY) || !valid_rule(rule) {
        return Response::text(400, "text/plain", "invalid rule or key");
    }
    match request.query.get("do").map_or("", String::as_str) {
        "get" => Response::text(200, "text/plain", store.get(rule, key).unwrap_or_default()),
        "set" => {
            let Some(value) = request.query.get("value") else {
                return Response::text(400, "text/plain", "missing value");
            };
            if store.set(rule, key, value) {
                Response::text(200, "text/plain", "")
            } else {
                Response::text(413, "text/plain", "value too large")
            }
        }
        "del" => {
            store.delete(rule, key);
            Response::text(200, "text/plain", "")
        }
        _ => Response::text(200, "text/plain", ""),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests assert on known-good fixtures")]

    use super::{CacheStore, handle};
    use crate::Request;

    fn request(query: &[(&str, &str)]) -> Request {
        Request {
            method: "GET".to_owned(),
            path: "/cache".to_owned(),
            query: query
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
            headers: Default::default(),
            body: Vec::new(),
            remote: None,
        }
    }

    #[test]
    fn persists_and_deletes_entries() {
        let path = std::env::temp_dir().join(format!(
            "pholix-cache-{}-{:?}.json",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_file(&path);
        {
            let store = CacheStore::open(Some(path.clone()));
            assert!(store.set("demo", "word", "你好"));
            assert_eq!(store.get("demo", "word").as_deref(), Some("你好"));
            assert!(store.set("demo", "other", "x"));
            assert!(store.delete("demo", "other"));
            assert!(store.get("demo", "other").is_none());
        }
        let store = CacheStore::open(Some(path.clone()));
        assert_eq!(store.get("demo", "word").as_deref(), Some("你好"));
        assert!(!store.set("demo", "empty", &"x".repeat(1024 * 1024 + 1)));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn route_gets_sets_and_deletes() {
        let store = CacheStore::open(None);
        let response = handle(
            &request(&[("do", "set"), ("key", "k"), ("value", "v")]),
            &store,
        );
        assert_eq!(response.status, 200);
        let response = handle(&request(&[("do", "get"), ("key", "k")]), &store);
        assert_eq!(response.body, b"v");
        let response = handle(&request(&[("do", "del"), ("key", "k")]), &store);
        assert_eq!(response.status, 200);
        assert!(
            handle(&request(&[("do", "get"), ("key", "k")]), &store)
                .body
                .is_empty()
        );
        assert_eq!(
            handle(&request(&[("do", "get"), ("key", "")]), &store).status,
            400
        );
        assert_eq!(
            handle(&request(&[("do", "set"), ("key", "k")]), &store).status,
            400
        );
    }
}
