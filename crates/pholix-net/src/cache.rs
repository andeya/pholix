//! 缓存键与 TV `CacheOptions` 的解析。

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

/// TV `CacheOptions`：毫秒 TTL、是否允许回退旧值、是否落盘。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheOptions {
    pub ttl_ms: u64,
    pub stale: bool,
    pub persist: bool,
}

impl Default for CacheOptions {
    fn default() -> Self {
        Self {
            ttl_ms: 0,
            stale: true,
            persist: false,
        }
    }
}

/// 缓存选项解析失败。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CacheOptionError {
    InvalidJson,
    NotObject,
    UnknownKey(String),
    MissingTtl,
    InvalidTtl,
    InvalidFlag(&'static str),
}

impl std::fmt::Display for CacheOptionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidJson => f.write_str("cache options must be JSON"),
            Self::NotObject => f.write_str("cache options must be an object"),
            Self::UnknownKey(key) => write!(f, "invalid cache option: {key}"),
            Self::MissingTtl => f.write_str("cache ttl requires integer milliseconds"),
            Self::InvalidTtl => f.write_str("cache ttl must not be negative"),
            Self::InvalidFlag(key) => write!(f, "cache {key} requires a boolean"),
        }
    }
}

impl std::error::Error for CacheOptionError {}

impl CacheOptions {
    /// 解析 `{"ttl":60000,"stale":true,"persist":false}`；未知键报错。
    ///
    /// # Errors
    /// 非 JSON、非对象、未知键、TTL 缺失或为负、布尔字段类型错误。
    pub fn from_json(text: &str) -> Result<Self, CacheOptionError> {
        let value: Value = serde_json::from_str(text).map_err(|_| CacheOptionError::InvalidJson)?;
        let object = value.as_object().ok_or(CacheOptionError::NotObject)?;
        for key in object.keys() {
            if !matches!(key.as_str(), "ttl" | "stale" | "persist") {
                return Err(CacheOptionError::UnknownKey(key.clone()));
            }
        }
        let ttl = match object.get("ttl") {
            None | Some(Value::Null) => return Err(CacheOptionError::MissingTtl),
            Some(Value::Number(number)) => number
                .as_u64()
                .filter(|value| *value <= i64::MAX as u64)
                .ok_or(CacheOptionError::InvalidTtl)?,
            Some(_) => return Err(CacheOptionError::MissingTtl),
        };
        let stale = flag(object, "stale", true)?;
        let persist = flag(object, "persist", false)?;
        Ok(Self {
            ttl_ms: ttl,
            stale,
            persist,
        })
    }

    /// TTL 为 0 表示不缓存。
    #[must_use]
    pub const fn enabled(self) -> bool {
        self.ttl_ms > 0
    }
}

fn flag(
    object: &Map<String, Value>,
    key: &'static str,
    fallback: bool,
) -> Result<bool, CacheOptionError> {
    match object.get(key) {
        None => Ok(fallback),
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(CacheOptionError::InvalidFlag(key)),
    }
}

/// 缓存键：`method + url + sorted(headers) + body hash`。
///
/// 头名与值在计算前去除首尾空白、头名转小写；同名头按插入顺序全部参与。
#[must_use]
pub fn cache_key(method: &str, url: &str, headers: &[(String, String)], body: &[u8]) -> String {
    let mut normalized: Vec<(String, String)> = headers
        .iter()
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    normalized.sort();

    let mut key = String::with_capacity(url.len() + 96);
    key.push_str(&method.trim().to_ascii_uppercase());
    key.push('\n');
    key.push_str(url.trim());
    key.push('\n');
    for (name, value) in &normalized {
        key.push_str(name);
        key.push('=');
        key.push_str(value);
        key.push('\n');
    }
    if !body.is_empty() {
        key.push_str(&hex(&Sha256::digest(body)));
    }
    key
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from(DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn cache_options_match_tv_defaults_and_validation() {
        let options = CacheOptions::from_json(r#"{"ttl":60000}"#).unwrap();
        assert_eq!(options.ttl_ms, 60_000);
        assert!(options.stale);
        assert!(!options.persist);

        assert_eq!(
            CacheOptions::from_json(r#"{"ttl":1,"extra":true}"#),
            Err(CacheOptionError::UnknownKey("extra".into()))
        );
        assert_eq!(
            CacheOptions::from_json(r#"{"ttl":-1}"#),
            Err(CacheOptionError::InvalidTtl)
        );
        assert_eq!(
            CacheOptions::from_json(r#"{"ttl":1,"stale":1}"#),
            Err(CacheOptionError::InvalidFlag("stale"))
        );
    }

    #[test]
    fn cache_key_ignores_header_order_and_name_case() {
        let a = cache_key(
            "get",
            "https://a.example/x",
            &[
                ("Accept".into(), " */* ".into()),
                ("X-Test".into(), "1".into()),
            ],
            b"",
        );
        let b = cache_key(
            "GET",
            "https://a.example/x",
            &[
                ("x-test".into(), "1".into()),
                ("accept".into(), "*/*".into()),
            ],
            b"",
        );
        assert_eq!(a, b);
    }

    #[test]
    fn disk_cache_round_trips_and_evicts_oldest() {
        let root = std::env::temp_dir().join(format!("pholix-net-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let cache = DiskCache::new(&root, 8).unwrap();
        cache
            .put(
                "first",
                &CacheEntry {
                    body: b"1234".to_vec(),
                    etag: Some("e1".into()),
                    last_modified: None,
                },
            )
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        cache
            .put(
                "second",
                &CacheEntry {
                    body: b"5678".to_vec(),
                    etag: None,
                    last_modified: Some("lm".into()),
                },
            )
            .unwrap();

        cache
            .put(
                "third",
                &CacheEntry {
                    body: b"90ab".to_vec(),
                    etag: None,
                    last_modified: None,
                },
            )
            .unwrap();
        assert!(cache.size().unwrap() <= 8);
        assert!(cache.get("first").unwrap().is_none());

        let second = cache.get("second").unwrap().unwrap();
        assert_eq!(second.body, b"5678");
        assert_eq!(second.last_modified.as_deref(), Some("lm"));
        assert!(cache.get("third").unwrap().is_some());
        cache.remove("second").unwrap();
        assert!(cache.get("second").unwrap().is_none());
        cache.clear().unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cache_key_hashes_body() {
        let empty = cache_key("POST", "https://a.example/x", &[], b"");
        let one = cache_key("POST", "https://a.example/x", &[], b"1");
        let two = cache_key("POST", "https://a.example/x", &[], b"2");
        assert_ne!(empty, one);
        assert_ne!(one, two);
        assert_eq!(one.len(), "POST\nhttps://a.example/x\n".len() + 64);
    }
}

/// 磁盘缓存条目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheEntry {
    pub body: Vec<u8>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

/// 按 512MB 上限淘汰的磁盘缓存；键经 SHA-256 后落盘，避免文件名注入。
#[derive(Debug, Clone)]
pub struct DiskCache {
    root: std::path::PathBuf,
    capacity: u64,
}

impl DiskCache {
    /// 创建目录（不存在时）。
    ///
    /// # Errors
    /// 目录创建失败。
    pub fn new(root: impl Into<std::path::PathBuf>, capacity: u64) -> std::io::Result<Self> {
        let root = root.into();
        std::fs::create_dir_all(&root)?;
        Ok(Self { root, capacity })
    }

    #[must_use]
    pub fn root(&self) -> &std::path::Path {
        &self.root
    }

    /// 读取命中项，并刷新 LRU 时间。
    ///
    /// # Errors
    /// 文件读取失败；元数据损坏按未命中处理。
    pub fn get(&self, key: &str) -> std::io::Result<Option<CacheEntry>> {
        let stem = self.stem(key);
        let body_path = self.root.join(format!("{stem}.bin"));
        let meta_path = self.root.join(format!("{stem}.json"));
        let body = match std::fs::read(&body_path) {
            Ok(body) => body,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let meta: StoredMeta = std::fs::read_to_string(&meta_path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        touch(&body_path);
        Ok(Some(CacheEntry {
            body,
            etag: meta.etag,
            last_modified: meta.last_modified,
        }))
    }

    /// 原子写入（临时文件 + rename），超限后按最旧时间淘汰。
    ///
    /// # Errors
    /// 写入或淘汰失败。
    pub fn put(&self, key: &str, entry: &CacheEntry) -> std::io::Result<()> {
        let stem = self.stem(key);
        let body_path = self.root.join(format!("{stem}.bin"));
        let meta_path = self.root.join(format!("{stem}.json"));
        write_atomic(&body_path, &entry.body)?;
        let meta = StoredMeta {
            key: key.to_owned(),
            time: now_millis(),
            etag: entry.etag.clone(),
            last_modified: entry.last_modified.clone(),
        };
        write_atomic(&meta_path, serde_json::to_vec(&meta)?.as_slice())?;
        self.evict()?;
        Ok(())
    }

    /// # Errors
    /// 删除失败（不存在视为成功）。
    pub fn remove(&self, key: &str) -> std::io::Result<()> {
        let stem = self.stem(key);
        for suffix in ["bin", "json"] {
            match std::fs::remove_file(self.root.join(format!("{stem}.{suffix}"))) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    /// 清空缓存目录。
    ///
    /// # Errors
    /// 目录遍历或删除失败。
    pub fn clear(&self) -> std::io::Result<()> {
        for entry in std::fs::read_dir(&self.root)? {
            let path = entry?.path();
            if path.is_file() {
                std::fs::remove_file(path)?;
            }
        }
        Ok(())
    }

    /// 当前占用字节数。
    ///
    /// # Errors
    /// 目录遍历失败。
    pub fn size(&self) -> std::io::Result<u64> {
        let mut total = 0;
        for entry in std::fs::read_dir(&self.root)? {
            let entry = entry?;
            if entry.file_type()?.is_file()
                && entry.path().extension().is_some_and(|ext| ext == "bin")
            {
                total += entry.metadata()?.len();
            }
        }
        Ok(total)
    }

    fn stem(&self, key: &str) -> String {
        hex(&Sha256::digest(key.as_bytes()))
    }

    fn evict(&self) -> std::io::Result<()> {
        let mut files = Vec::new();
        let mut total = 0;
        for entry in std::fs::read_dir(&self.root)? {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            if entry.path().extension().is_some_and(|ext| ext == "bin") {
                let metadata = entry.metadata()?;
                total += metadata.len();
                files.push((
                    metadata.modified().unwrap_or(std::time::UNIX_EPOCH),
                    entry.path(),
                ));
            }
        }
        if total <= self.capacity {
            return Ok(());
        }
        files.sort();
        for (_, path) in files {
            let len = std::fs::metadata(&path).map_or(0, |meta| meta.len());
            std::fs::remove_file(path.with_extension("json")).ok();
            std::fs::remove_file(&path)?;
            total = total.saturating_sub(len);
            if total <= self.capacity {
                break;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
struct StoredMeta {
    key: String,
    time: u64,
    etag: Option<String>,
    last_modified: Option<String>,
}

fn now_millis() -> u64 {
    #[cfg(target_arch = "wasm32")]
    {
        js_sys::Date::now() as u64
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |duration| duration.as_millis() as u64)
    }
}

fn touch(path: &std::path::Path) {
    if let Ok(file) = std::fs::File::open(path) {
        file.set_modified(std::time::SystemTime::now()).ok();
    }
}

fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&temp, bytes)?;
    std::fs::rename(temp, path)
}
