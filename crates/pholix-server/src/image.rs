//! TV `ImgUtil.cache` / `Image.java`：把内嵌图片 data URI 缓存为 `/image/<md5>`。
//!
//! 宿主把 data URI 交给 [`ImageCache::cache`] 换取短地址，服务端按地址返回原图；
//! 缓存按解码后字节计最多 16 MiB（TV `ImgUtil.MAX_CACHE_SIZE`）。

use std::collections::VecDeque;
use std::sync::Mutex;

use crate::{Request, Response};

const MAX_DATA_URI_LENGTH: usize = 8 * 1024 * 1024;
const MAX_CACHE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug)]
struct Entry {
    key: String,
    mime: String,
    bytes: Vec<u8>,
}

#[derive(Debug, Default)]
struct Inner {
    entries: VecDeque<Entry>,
    bytes: usize,
}

/// 内嵌图片缓存；`cache` 返回 `/image/<md5>`，`handle` 按地址取回字节。
#[derive(Debug)]
pub struct ImageCache {
    inner: Mutex<Inner>,
    limit: usize,
}

impl Default for ImageCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ImageCache {
    #[must_use]
    pub fn new() -> Self {
        Self::with_limit(MAX_CACHE_BYTES)
    }

    fn with_limit(limit: usize) -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
            limit,
        }
    }

    /// 非 data URI 原样返回；data URI 解码缓存后返回 `/image/<md5>`，非法或超限返回 `None`。
    #[must_use]
    pub fn cache(&self, url: &str) -> Option<String> {
        if !pholix_core::data_uri::is_data_uri(url.trim()) {
            return Some(url.to_owned());
        }
        if url.len() > MAX_DATA_URI_LENGTH {
            return None;
        }
        let image = pholix_core::data_uri::decode_image(url)?;
        let key = md5_hex(url);
        let Ok(mut inner) = self.inner.lock() else {
            return None;
        };
        if let Some(index) = inner.entries.iter().position(|entry| entry.key == key) {
            if let Some(entry) = inner.entries.remove(index) {
                inner.bytes -= entry.bytes.len();
            }
        }
        inner.bytes += image.bytes.len();
        inner.entries.push_back(Entry {
            key: key.clone(),
            mime: image.mime,
            bytes: image.bytes,
        });
        while inner.bytes > self.limit {
            let Some(entry) = inner.entries.pop_front() else {
                break;
            };
            inner.bytes -= entry.bytes.len();
        }
        Some(format!("/image/{key}"))
    }

    fn get(&self, key: &str) -> Option<(String, Vec<u8>)> {
        let inner = self.inner.lock().ok()?;
        inner
            .entries
            .iter()
            .find(|entry| entry.key == key)
            .map(|entry| (entry.mime.clone(), entry.bytes.clone()))
    }
}

/// 处理 `/image/<md5>`；其它路径返回 `None`。
#[must_use]
pub fn handle(request: &Request, cache: &ImageCache) -> Option<Response> {
    let key = request.path.strip_prefix("/image/")?;
    if key.is_empty() || key.contains('/') {
        return Some(Response::text(
            404,
            "text/plain; charset=utf-8",
            "not found",
        ));
    }
    if request.method != "GET" && request.method != "HEAD" {
        return Some(Response::text(
            405,
            "text/plain; charset=utf-8",
            "method not allowed",
        ));
    }
    Some(match cache.get(key) {
        Some((mime, bytes)) => Response::bytes(200, &mime, bytes),
        None => Response::text(404, "text/plain; charset=utf-8", "not found"),
    })
}

fn md5_hex(input: &str) -> String {
    use md5::{Digest as _, Md5};
    let digest = Md5::digest(input.as_bytes());
    let mut text = String::with_capacity(32);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(text, "{byte:02x}");
    }
    text
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;
    use std::collections::BTreeMap;

    fn get(path: &str) -> Request {
        Request {
            method: "GET".to_owned(),
            path: path.to_owned(),
            query: BTreeMap::new(),
            headers: BTreeMap::new(),
            body: Vec::new(),
            remote: None,
        }
    }

    #[test]
    fn caches_data_uris_as_md5_addresses() {
        let cache = ImageCache::new();
        assert_eq!(
            cache.cache("https://img/p.jpg").as_deref(),
            Some("https://img/p.jpg")
        );
        assert!(cache.cache("data:image/png;base64,@@@").is_none());
        assert!(cache.cache("data:image/png;base64,YWJj").is_some());
        let address = cache.cache("data:image/png;base64,YWJj").unwrap();
        let key = address.strip_prefix("/image/").unwrap();
        assert_eq!(key.len(), 32);
        let response = handle(&get(&address), &cache).unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(response.content_type, "image/png");
        assert_eq!(response.body, b"abc");
        assert_eq!(
            handle(&get("/image/00000000000000000000000000000000"), &cache)
                .unwrap()
                .status,
            404
        );
        assert_eq!(handle(&get("/image/"), &cache).unwrap().status, 404);
        assert!(handle(&get("/other"), &cache).is_none());
        let mut post = get(&address);
        post.method = "POST".to_owned();
        assert_eq!(handle(&post, &cache).unwrap().status, 405);
    }

    #[test]
    fn evicts_oldest_entries_past_the_weight_limit() {
        let cache = ImageCache::with_limit(7);
        let first = cache.cache("data:image/png;base64,YWJj").unwrap();
        let second = cache.cache("data:image/png;base64,YWJjZA==").unwrap();
        assert_eq!(handle(&get(&first), &cache).unwrap().status, 200);
        assert_eq!(handle(&get(&second), &cache).unwrap().status, 200);
        let third = cache.cache("data:image/png;base64,YWJjZGU=").unwrap();
        assert_eq!(handle(&get(&first), &cache).unwrap().status, 404);
        assert_eq!(handle(&get(&second), &cache).unwrap().status, 404);
        assert_eq!(handle(&get(&third), &cache).unwrap().status, 200);
        // 重新缓存同一地址会移到最新并保持字节计数。
        let again = cache.cache("data:image/png;base64,YWJjZGU=").unwrap();
        assert_eq!(again, third);
        assert_eq!(handle(&get(&third), &cache).unwrap().status, 200);
    }
}
