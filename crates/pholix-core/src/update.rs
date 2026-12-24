//! 更新检查与更新包校验（TV `Github.java`、`UpdatePackage.java` 的纯逻辑部分）。
//!
//! 下载、安装与平台通知留给宿主；这里只处理发布列表选择、更新说明与文件校验。

use std::path::Path;

use serde_json::Value;
use sha2::{Digest as _, Sha256};

/// 一个通过校验的更新包。
/// 更新包校验失败。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateError(String);

impl UpdateError {
    /// 用一条说明构造错误。
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }

    /// 底层消息。
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for UpdateError {}

impl From<String> for UpdateError {
    fn from(message: String) -> Self {
        Self(message)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdatePackage {
    pub version: String,
    pub url: String,
    pub size: u64,
    /// 空串或 `sha256:<64 位十六进制>`。
    pub digest: String,
}

impl UpdatePackage {
    /// 校验字段；`digest` 为空表示不做哈希校验。
    ///
    /// # Errors
    /// 版本/地址为空、大小非正或 digest 格式非法。
    pub fn new(
        version: impl Into<String>,
        url: impl Into<String>,
        size: u64,
        digest: impl Into<String>,
    ) -> Result<Self, UpdateError> {
        let version = version.into();
        let url = url.into();
        let digest = digest.into();
        if version.trim().is_empty() || url.trim().is_empty() || size == 0 {
            return Err(UpdateError::new("更新包缺少版本、地址或大小"));
        }
        if !digest.is_empty() && !valid_digest(&digest) {
            return Err(UpdateError::new("更新包校验和格式非法"));
        }
        Ok(Self {
            version,
            url,
            size,
            digest,
        })
    }

    /// 缓存文件名：`update-<sha256(url\nversion\nsize\ndigest)>.apk`。
    #[must_use]
    pub fn file_name(&self) -> String {
        let key = format!(
            "{}\n{}\n{}\n{}",
            self.url, self.version, self.size, self.digest
        );
        format!("update-{}.apk", sha256_hex(key.as_bytes()))
    }

    /// 校验文件大小与（可选）SHA-256。
    ///
    /// # Errors
    /// 文件不存在、大小不符或哈希不符。
    pub fn verify_file(&self, path: &Path) -> Result<(), UpdateError> {
        let metadata = std::fs::metadata(path)
            .map_err(|error| UpdateError::new(format!("读取更新包失败：{error}")))?;
        if !metadata.is_file() || metadata.len() != self.size {
            return Err(UpdateError::new("更新包大小不匹配"));
        }
        if self.digest.is_empty() {
            return Ok(());
        }
        let expected = self
            .digest
            .strip_prefix("sha256:")
            .ok_or_else(|| "更新包校验和格式非法".to_owned())?;
        let actual = sha256_file_hex(path)?;
        if !actual.eq_ignore_ascii_case(expected) {
            return Err(UpdateError::new("更新包校验和不匹配"));
        }
        Ok(())
    }
}

/// 从 GitHub releases JSON 中挑选比 `current_version` 新的正式发布包。
///
/// 跳过 draft/prerelease、版本号非法或没有目标资产（`state == "uploaded"`）的发布。
///
/// # Errors
/// `current_version` 不是 `x.y.z`，或选中的资产字段非法。
pub fn select_release(
    releases: &Value,
    current_version: &str,
    asset_name: &str,
) -> Result<Option<UpdatePackage>, UpdateError> {
    let mut latest = parse_version(current_version).ok_or_else(|| "当前版本号非法".to_owned())?;
    let mut selected = None;
    let Some(releases) = releases.as_array() else {
        return Ok(None);
    };
    for release in releases {
        let Some(release) = release.as_object() else {
            continue;
        };
        if release.get("draft").and_then(Value::as_bool) == Some(true)
            || release.get("prerelease").and_then(Value::as_bool) == Some(true)
        {
            continue;
        }
        let tag = release
            .get("tag_name")
            .and_then(Value::as_str)
            .unwrap_or("");
        let Some(candidate) = parse_version(tag) else {
            continue;
        };
        if !is_newer(candidate, latest) {
            continue;
        }
        let Some(asset) = find_asset(release.get("assets"), asset_name) else {
            continue;
        };
        let version = tag.strip_prefix('v').unwrap_or(tag).to_owned();
        let url = asset
            .get("browser_download_url")
            .and_then(Value::as_str)
            .unwrap_or("");
        let size = asset.get("size").and_then(Value::as_u64).unwrap_or(0);
        let digest = asset.get("digest").and_then(Value::as_str).unwrap_or("");
        latest = candidate;
        selected = Some(UpdatePackage::new(version, url, size, digest)?);
    }
    Ok(selected)
}

/// TV `Github.getNotes`：多版本说明按 `# 電視版 ` / `# 手機版 ` 分段，单版本说明原样返回。
#[must_use]
pub fn release_notes(body: &str, leanback: bool) -> String {
    let heading = if leanback {
        "# 電視版 "
    } else {
        "# 手機版 "
    };
    let mut notes = String::new();
    let mut has_sections = false;
    let mut selected = false;
    for line in body.lines() {
        let text = line.trim();
        if text.starts_with("# 電視版 ") || text.starts_with("# 手機版 ") {
            has_sections = true;
            selected = text.starts_with(heading);
        } else if text.starts_with("# ") {
            selected = false;
        } else if selected && !text.is_empty() {
            if !notes.is_empty() {
                notes.push('\n');
            }
            if let Some(rest) = text.strip_prefix("* ").or_else(|| text.strip_prefix("- ")) {
                notes.push_str("• ");
                notes.push_str(rest);
            } else {
                notes.push_str(text);
            }
        }
    }
    if has_sections {
        notes
    } else {
        body.trim().to_owned()
    }
}

fn find_asset<'a>(
    assets: Option<&'a Value>,
    name: &str,
) -> Option<&'a serde_json::Map<String, Value>> {
    let assets = assets?.as_array()?;
    assets.iter().find_map(|asset| {
        let asset = asset.as_object()?;
        (asset.get("name").and_then(Value::as_str) == Some(name)
            && asset.get("state").and_then(Value::as_str) == Some("uploaded"))
        .then_some(asset)
    })
}

fn parse_version(tag: &str) -> Option<[u64; 3]> {
    let tag = tag.strip_prefix('v').unwrap_or(tag);
    let mut parts = tag.split('.');
    let mut version = [0_u64; 3];
    for slot in &mut version {
        let part = parts.next()?;
        if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        *slot = part.parse().ok()?;
    }
    parts.next().is_none().then_some(version)
}

fn is_newer(candidate: [u64; 3], current: [u64; 3]) -> bool {
    for (candidate, current) in candidate.into_iter().zip(current) {
        if candidate != current {
            return candidate > current;
        }
    }
    false
}

fn valid_digest(digest: &str) -> bool {
    digest
        .strip_prefix("sha256:")
        .is_some_and(|hash| hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut text = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(text, "{byte:02x}");
    }
    text
}

fn sha256_file_hex(path: &Path) -> Result<String, UpdateError> {
    use std::io::Read as _;
    let mut file = std::fs::File::open(path)
        .map_err(|error| UpdateError::new(format!("读取更新包失败：{error}")))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| UpdateError::new(format!("读取更新包失败：{error}")))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let digest = hasher.finalize();
    let mut text = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(text, "{byte:02x}");
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;
    use serde_json::json;

    #[test]
    fn selects_the_newest_uploaded_release() {
        let releases = json!([
            {
                "tag_name": "v1.2.0",
                "draft": false,
                "prerelease": false,
                "assets": [
                    {"name": "phone-arm64.apk", "state": "uploaded", "browser_download_url": "https://dl/1.2.0", "size": 100, "digest": "sha256:0000000000000000000000000000000000000000000000000000000000000000"}
                ]
            },
            {
                "tag_name": "v1.4.0",
                "draft": true,
                "assets": [
                    {"name": "phone-arm64.apk", "state": "uploaded", "browser_download_url": "https://dl/1.4.0", "size": 100}
                ]
            },
            {
                "tag_name": "v1.3.0",
                "prerelease": true,
                "assets": [
                    {"name": "phone-arm64.apk", "state": "uploaded", "browser_download_url": "https://dl/1.3.0", "size": 100}
                ]
            },
            {
                "tag_name": "v1.2.5",
                "assets": [
                    {"name": "phone-arm64.apk", "state": "uploading", "browser_download_url": "https://dl/1.2.5", "size": 100}
                ]
            }
        ]);
        let selected = select_release(&releases, "1.1.0", "phone-arm64.apk")
            .unwrap()
            .unwrap();
        assert_eq!(selected.version, "1.2.0");
        assert_eq!(selected.url, "https://dl/1.2.0");
        assert!(
            select_release(&releases, "1.2.0", "phone-arm64.apk")
                .unwrap()
                .is_none()
        );
        assert!(select_release(&releases, "bad", "phone-arm64.apk").is_err());
        assert!(
            select_release(&releases, "1.0.0", "missing.apk")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn extracts_notes_for_the_requested_flavor() {
        let body = "# 手機版 v1.2.0\n* 手机更新\n# 電視版 v1.2.0\n- 电视更新\n# 其他\n其他";
        assert_eq!(release_notes(body, true), "• 电视更新");
        assert_eq!(release_notes(body, false), "• 手机更新");
        assert_eq!(
            release_notes("单版本说明\n第二行", true),
            "单版本说明\n第二行"
        );
    }

    #[test]
    fn verifies_size_and_sha256() {
        let path = std::env::temp_dir().join(format!(
            "pholix-update-{}-{:?}.bin",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::write(&path, b"update-bytes").unwrap();
        let hash = sha256_hex(b"update-bytes");
        let package =
            UpdatePackage::new("1.2.0", "https://dl/app", 12, format!("sha256:{hash}")).unwrap();
        package.verify_file(&path).unwrap();
        let upper = UpdatePackage::new(
            "1.2.0",
            "https://dl/app",
            12,
            format!("sha256:{}", hash.to_ascii_uppercase()),
        )
        .unwrap();
        upper.verify_file(&path).unwrap();
        let wrong_size = UpdatePackage::new("1.2.0", "https://dl/app", 13, "").unwrap();
        assert_eq!(
            wrong_size.verify_file(&path).unwrap_err().message(),
            "更新包大小不匹配"
        );
        let wrong_hash = UpdatePackage::new(
            "1.2.0",
            "https://dl/app",
            12,
            "sha256:ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
        )
        .unwrap();
        assert_eq!(
            wrong_hash.verify_file(&path).unwrap_err().message(),
            "更新包校验和不匹配"
        );
        assert!(UpdatePackage::new("", "https://dl/app", 12, "").is_err());
        assert!(UpdatePackage::new("1.2.0", "https://dl/app", 0, "").is_err());
        assert!(UpdatePackage::new("1.2.0", "https://dl/app", 12, "sha256:abc").is_err());
        assert!(package.file_name().starts_with("update-"));
        assert!(package.file_name().ends_with(".apk"));
        let _ = std::fs::remove_file(path);
    }
}
